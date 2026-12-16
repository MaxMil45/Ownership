//! `oe lab freeze|paper|mark|recommend`: frozen strategies, the paper book and
//! the recommendations list (ADR 0018). Local only.

use crate::labcmd::{load_strategy, parse_as_of};
use oe_core::Date;
use oe_store::lab as store;
use oe_store::lab_recommend;
use std::path::PathBuf;

fn connect() -> Result<oe_store::Client, String> {
    let url = std::env::var("DATABASE_URL")
        .map_err(|_| "DATABASE_URL is not set (see `oe db-status`)".to_string())?;
    oe_store::connect(&url).map_err(|e| e.to_string())
}

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

/// Today's date (US Eastern, matching SEC `known_on` and market close).
pub fn today() -> Date {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let utc_day = Date::from_ymd(1970, 1, 1)
        .expect("epoch")
        .add_days((secs / 86_400) as i32);
    let rem = secs % 86_400;
    let stamp = format!(
        "{utc_day}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        (rem / 60) % 60,
        rem % 60
    );
    oe_core::us_eastern_date(&stamp).unwrap_or(utc_day)
}

pub fn freeze(argv: &[String]) -> Result<(), String> {
    let [key] = argv else {
        return Err("usage: oe lab freeze <name|hash>".into());
    };
    let mut client = connect()?;
    let (st, _) = load_strategy(&mut client, key)?;
    let tier = store::tier_of(&mut client, &st.hash()).map_err(err)?;
    if matches!(tier, oe_lab::Tier::T0 | oe_lab::Tier::Retired) {
        return Err(format!(
            "tier {}: only a backtested strategy that has not failed its holdout can be frozen",
            tier.code()
        ));
    }
    let content = format!("{}\n{}", st.canonical_json(), store::METHOD);
    let sha = oe_store::sha256_hex(content.as_bytes());
    let row = store::freeze_strategy(&mut client, &st, &sha).map_err(err)?;
    let dir = PathBuf::from("lab/frozen");
    std::fs::create_dir_all(&dir).map_err(err)?;
    let file = dir.join(format!("{}.freeze", st.name));
    std::fs::write(
        &file,
        format!(
            "name={}\nhash={}\nmethod={}\nfrozen_at={}\nsha256={}\ncanonical={}\n",
            row.name,
            row.strategy_hash,
            row.method,
            row.frozen_at,
            row.freeze_sha256,
            st.canonical_json()
        ),
    )
    .map_err(err)?;
    println!(
        "frozen {} ({}) at tier {} on {}; registration {}",
        st.name,
        &row.strategy_hash[..12],
        tier.code(),
        row.frozen_at,
        file.display()
    );
    println!("From now on `oe lab paper` logs its picks as they appear. A frozen strategy cannot be edited: a change is a new strategy.");
    Ok(())
}

pub fn paper(argv: &[String]) -> Result<(), String> {
    for a in argv {
        if a != "--all" {
            return Err(format!("unexpected argument {a:?}"));
        }
    }
    let mut client = connect()?;
    let end = store::price_end(&mut client)
        .map_err(err)?
        .ok_or("no prices: run `oe prices-import` first")?;
    let frozen = store::frozen_strategies(&mut client).map_err(err)?;
    if frozen.is_empty() {
        println!("no frozen strategies");
        return Ok(());
    }
    let age = end.days_until(today());
    if age > lab_recommend::STALE_AFTER_DAYS {
        println!("note: prices are {age} days old (the file ends {end}); picks are logged from the signals, marks wait for fresh prices");
    }
    for f in &frozen {
        let Some(row) = store::find_strategy(&mut client, &f.strategy_hash).map_err(err)? else {
            continue;
        };
        let st = oe_lab::Strategy::from_json(&row.json).map_err(err)?;
        let as_of = today().max(end);
        let inputs = store::load_candidate_inputs(
            &mut client,
            &store::families_of(&st),
            as_of.add_days(-10),
            as_of,
        )
        .map_err(err)?;
        let (picks, _) = oe_lab::candidates(&inputs, &st, as_of, 10);
        let refs: Vec<String> = picks.iter().map(|c| c.reference.clone()).collect();
        let receipts = store::signal_receipts(&mut client, &st.family, &refs).map_err(err)?;
        let log: Vec<store::PaperPick> = picks
            .iter()
            .map(|c| store::PaperPick {
                reference: c.reference.clone(),
                issuer_cik: c.issuer_cik,
                known_on: c.known_on.to_string(),
                receipt: receipts.get(&c.reference).cloned(),
                rank_value: c.rank_value,
            })
            .collect();
        let added = store::append_paper(&mut client, &f.strategy_hash, &log).map_err(err)?;
        let problems = store::verify_paper_chain(&mut client, &f.strategy_hash).map_err(err)?;
        println!(
            "{}: {} candidate(s) now, {added} new in the paper book{}",
            f.name,
            picks.len(),
            if problems.is_empty() {
                String::new()
            } else {
                format!("; CHAIN PROBLEMS: {}", problems.join("; "))
            }
        );
    }
    Ok(())
}

pub fn mark(argv: &[String]) -> Result<(), String> {
    if let Some(a) = argv.first() {
        return Err(format!("unexpected argument {a:?}"));
    }
    let mut client = connect()?;
    let end = store::price_end(&mut client)
        .map_err(err)?
        .ok_or("no prices: run `oe prices-import` first")?;
    let age = end.days_until(today());
    if age > lab_recommend::STALE_AFTER_DAYS {
        return Err(format!(
            "prices are {age} days old (the file ends {end}); marks are not computed on stale prices. Import a fresh file first."
        ));
    }
    for f in store::frozen_strategies(&mut client).map_err(err)? {
        let marks = store::rebuild_marks(&mut client, &f.strategy_hash).map_err(err)?;
        let priced = marks.iter().filter(|m| m.entry_close.is_some()).count();
        let late = marks.iter().filter(|m| m.late).count();
        println!(
            "{}: {} paper picks, {priced} with an entry close, {late} logged late (shown, never counted)",
            f.name,
            marks.len()
        );
        if let Some((fw, bt)) =
            store::forward_summary(&mut client, &f.strategy_hash).map_err(err)?
        {
            println!(
                "  forward record: {:.1} months, {} closed positions, excess vs placebo {:.1}% (lower end {:.1}%), deflated Sharpe {:.2}",
                fw.months,
                fw.closed_positions,
                fw.excess_placebo_mean * 100.0,
                fw.excess_placebo_lo * 100.0,
                bt.deflated_sharpe
            );
        }
    }
    Ok(())
}

pub fn recommend(argv: &[String]) -> Result<(), String> {
    let mut as_of: Option<Date> = None;
    let mut scope = lab_recommend::Scope::Frozen;
    let mut it = argv.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--as-of" => as_of = Some(parse_as_of(&mut it)?),
            "--tested" => scope = lab_recommend::Scope::Tested,
            other => return Err(format!("unexpected argument {other:?}")),
        }
    }
    let mut client = connect()?;
    let r = lab_recommend::recommendations_in(&mut client, as_of, today(), scope).map_err(err)?;
    let md = lab_recommend::markdown(&r);
    let dir = PathBuf::from("data/lab");
    std::fs::create_dir_all(&dir).map_err(err)?;
    let file = dir.join("recommendations.md");
    std::fs::write(&file, &md).map_err(err)?;
    println!("{}", r.heading);
    println!(
        "{} row(s) from {} strategy(ies); wrote {}",
        r.rows.len(),
        r.frozen_strategies,
        file.display()
    );
    for (i, row) in r.rows.iter().enumerate().take(10) {
        println!(
            "  {:>2}. {} {}  tier {}  {} strategy(ies){}",
            i + 1,
            row.name
                .clone()
                .unwrap_or_else(|| format!("CIK {}", row.issuer_cik)),
            row.ticker.clone().unwrap_or_default(),
            row.best_tier.code(),
            row.picks.len(),
            if row.serious { "  SERIOUS WARNING" } else { "" }
        );
    }
    println!("{}", r.sentence);
    Ok(())
}
