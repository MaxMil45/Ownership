//! `oe lab ...`: the personal Strategy Lab (ADR 0018, `lab/method.v1.md`).
//! Prices, results and the paper book stay in the database and `data/lab/`.

use oe_core::Date;
use oe_edgar::json::{self, Json};
use oe_lab::{Strategy, Tier};
use oe_store::lab as store;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

const USAGE: &str = "usage:
  oe lab signals [--congress|--if-frozen|--if-tested]
                                       rebuild the signal table from the ledger (minutes);
                                       --if-frozen / --if-tested rebuild only when a strategy is
                                       frozen / backtested, keeping the last build's Congress setting
  oe lab check <file.json>             validate a strategy and print its hash
  oe lab new <file.json>               validate and save a strategy
  oe lab backtest <name|hash|file> [--holdout --yes-spend-look]
                                       backtest on the development window (or spend the one holdout look)
  oe lab trials                        strategies tried, holdout looks, tiers
  oe lab candidates <name|hash> [--as-of YYYY-MM-DD]
                                       today's picks of a strategy
  oe lab report <name|hash>            write data/lab/<name>/report.md and positions.csv
  oe lab freeze <name|hash>            promote a backtested strategy to paper trading
  oe lab paper [--all]                 log today's picks of every frozen strategy
  oe lab mark                          mark the paper book against prices
  oe lab recommend [--as-of DAY] [--tested]
                                       the recommendations list (data/lab/recommendations.md);
                                       --tested: today's picks of every backtested strategy";

fn connect() -> Result<oe_store::Client, String> {
    let url = std::env::var("DATABASE_URL")
        .map_err(|_| "DATABASE_URL is not set (see `oe db-status`)".to_string())?;
    oe_store::connect(&url).map_err(|e| e.to_string())
}

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

pub fn lab(argv: &[String]) -> Result<(), String> {
    let rest = argv.get(1..).unwrap_or(&[]);
    match argv.first().map(String::as_str) {
        Some("signals") => signals(rest),
        Some("check") => check(rest, false),
        Some("new") => check(rest, true),
        Some("backtest") => backtest(rest),
        Some("trials") => trials(),
        Some("candidates") => candidates(rest),
        Some("report") => report(rest),
        Some("freeze") => crate::labbook::freeze(rest),
        Some("paper") => crate::labbook::paper(rest),
        Some("mark") => crate::labbook::mark(rest),
        Some("recommend") => crate::labbook::recommend(rest),
        _ => Err(USAGE.to_string()),
    }
}

fn signals(argv: &[String]) -> Result<(), String> {
    let mut congress = false;
    let mut if_frozen = false;
    let mut if_tested = false;
    for a in argv {
        match a.as_str() {
            "--congress" => congress = true,
            "--if-frozen" => if_frozen = true,
            "--if-tested" => if_tested = true,
            other => return Err(format!("unexpected argument {other:?}")),
        }
    }
    let mut client = connect()?;
    if if_frozen || if_tested {
        if congress {
            return Err("--if-frozen / --if-tested keep the last build's Congress setting; do not combine them with --congress".into());
        }
        let none = if if_tested {
            !store::list_strategies(&mut client)
                .map_err(err)?
                .iter()
                .any(|s| s.dev_runs > 0)
        } else {
            store::frozen_strategies(&mut client)
                .map_err(err)?
                .is_empty()
        };
        if none {
            let what = if if_tested { "backtested" } else { "frozen" };
            println!("no {what} strategies: signals not rebuilt");
            return Ok(());
        }
        congress = store::last_signal_build(&mut client)
            .map_err(err)?
            .is_some_and(|b| b.1);
    }
    let t = std::time::Instant::now();
    let b = store::build_signals(&mut client, congress).map_err(err)?;
    println!(
        "{} signals in {:.0} s ({}), {} pool rows",
        b.rows,
        t.elapsed().as_secs_f64(),
        if congress {
            "with Congress data, personal use only"
        } else {
            "no Congress data"
        },
        b.pool_rows
    );
    for (f, n) in &b.by_family {
        println!("  {f:<28} {n}");
    }
    Ok(())
}

/// A strategy from a file, or from the database by name or hash.
pub fn load_strategy(
    client: &mut oe_store::Client,
    key: &str,
) -> Result<(Strategy, String), String> {
    let p = Path::new(key);
    if p.is_file() {
        let text = std::fs::read_to_string(p).map_err(|e| format!("{key}: {e}"))?;
        let st = Strategy::from_json(&text).map_err(err)?;
        return Ok((st, text));
    }
    let row = store::find_strategy(client, key)
        .map_err(err)?
        .ok_or_else(|| format!("no strategy {key:?}: give a file, a saved name or a hash"))?;
    let st = Strategy::from_json(&row.json).map_err(err)?;
    Ok((st, row.json))
}

fn check(argv: &[String], save: bool) -> Result<(), String> {
    let [file] = argv else {
        return Err(USAGE.to_string());
    };
    let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
    let st = Strategy::from_json(&text).map_err(err)?;
    println!("{}  {}", st.hash(), st.name);
    if oe_lab::strategy::is_congress(&st.family) {
        println!("note: this strategy reads Congress data (personal use only; `oe lab signals --congress`)");
    }
    if save {
        let mut client = connect()?;
        store::save_strategy(&mut client, &st, &text).map_err(err)?;
        println!("saved");
    }
    Ok(())
}

fn pct(x: f64) -> String {
    if !x.is_finite() {
        return "–".into();
    }
    let t = format!("{:.1}", x * 100.0);
    if t == "0.0" || t == "-0.0" {
        "0.0%".into()
    } else if x > 0.0 {
        format!("+{t}%")
    } else {
        format!("{t}%")
    }
}

fn f(j: &Json, path: &[&str]) -> f64 {
    let mut cur = j;
    for k in path {
        match cur.get(k) {
            Some(n) => cur = n,
            None => return f64::NAN,
        }
    }
    cur.as_f64().unwrap_or(f64::NAN)
}

fn summary(j: &Json) -> String {
    let h = j.get("headline");
    let hf = |k: &str| h.map(|h| f(h, &[k])).unwrap_or(f64::NAN);
    format!(
        "return {} a year (SPY {}), vs placebo {} [{}, {}], deflated Sharpe {:.2}, {} trades, {:.1} positions on average, unpriceable {}",
        pct(hf("ann_return")),
        pct(f(j, &["spy", "ann_return"])),
        pct(f(j, &["excess_placebo", "mean"])),
        pct(f(j, &["excess_placebo", "lo"])),
        pct(f(j, &["excess_placebo", "hi"])),
        f(j, &["deflated_sharpe"]),
        hf("trades"),
        hf("avg_positions"),
        pct(f(j, &["unpriceable_share"])),
    )
}

fn backtest(argv: &[String]) -> Result<(), String> {
    let mut key: Option<String> = None;
    let mut holdout = false;
    let mut confirmed = false;
    for a in argv {
        match a.as_str() {
            "--holdout" => holdout = true,
            "--yes-spend-look" => confirmed = true,
            s if s.starts_with('-') => return Err(format!("unexpected argument {s:?}")),
            s if key.is_none() => key = Some(s.to_string()),
            s => return Err(format!("unexpected argument {s:?}")),
        }
    }
    let key = key.ok_or_else(|| USAGE.to_string())?;
    let mut client = connect()?;
    let (st, text) = load_strategy(&mut client, &key)?;
    if holdout {
        let (looks, _) = store::holdout_looks(&mut client, &st.hash()).map_err(err)?;
        println!(
            "The holdout ({} to the end of the price file) has been looked at {looks} time(s). A strategy gets ONE look, and it counts for everyone.",
            store::HOLDOUT_START
        );
        if !confirmed {
            println!("Type exactly:  I understand this spends a look");
            let mut line = String::new();
            std::io::stdin().read_line(&mut line).map_err(err)?;
            if line.trim() != "I understand this spends a look" {
                return Err("not confirmed; nothing was run".into());
            }
        }
    }
    let t = std::time::Instant::now();
    let (run, bt) = store::run_backtest(&mut client, &st, &text, holdout).map_err(err)?;
    let secs = t.elapsed().as_secs_f64();
    let j = json::parse(&run.result).map_err(err)?;
    println!(
        "{} ({}) {} window {} .. {} in {secs:.1} s, run {}",
        st.name,
        &st.hash()[..12],
        if holdout { "HOLDOUT" } else { "development" },
        run.window_start,
        run.window_end,
        run.run_id
    );
    println!("  {}", summary(&j));
    for s in &bt.scenarios {
        println!(
            "  delisting scenario {:>5}: return {} a year, excess vs SPY {}",
            pct(s.scenario),
            pct(s.metrics.ann_return),
            pct(s.excess_vs_spy_ann)
        );
    }
    if bt.fragile_to_delistings {
        println!("  fragile to delistings: the edge over SPY disappears if delisted companies lose everything");
    }
    let tier = store::tier_of(&mut client, &st.hash()).map_err(err)?;
    println!("  tier: {}", tier.code());
    if holdout {
        println!("  The holdout look is spent for this strategy.");
    }
    Ok(())
}

fn trials() -> Result<(), String> {
    let mut client = connect()?;
    let n = store::trial_count(&mut client).map_err(err)?;
    let (looks, _) = store::holdout_looks(&mut client, "").map_err(err)?;
    println!("{n} strateg(ies) tried on the development window; the holdout has been looked at {looks} time(s).");
    if looks >= store::WORN_AFTER_LOOKS {
        println!(
            "warning: after {} looks a passed holdout means little.",
            store::WORN_AFTER_LOOKS
        );
    }
    for s in store::list_strategies(&mut client).map_err(err)? {
        let tier = store::tier_of(&mut client, &s.hash).map_err(err)?;
        println!(
            "  {:<8} {:<30} {}  {} dev run(s){}{}",
            tier.code(),
            s.name,
            &s.hash[..12],
            s.dev_runs,
            if s.holdout_runs > 0 {
                ", holdout looked at"
            } else {
                ""
            },
            if s.frozen { ", frozen" } else { "" },
        );
    }
    Ok(())
}

pub fn parse_as_of(it: &mut std::slice::Iter<String>) -> Result<Date, String> {
    let t = it
        .next()
        .ok_or("--as-of needs a date, for example 2026-12-11")?;
    t.parse::<Date>()
        .map_err(|_| format!("--as-of needs a date, not {t:?}"))
}

fn candidates(argv: &[String]) -> Result<(), String> {
    let mut key: Option<String> = None;
    let mut as_of: Option<Date> = None;
    let mut it = argv.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--as-of" => as_of = Some(parse_as_of(&mut it)?),
            s if s.starts_with('-') => return Err(format!("unexpected argument {s:?}")),
            s if key.is_none() => key = Some(s.to_string()),
            s => return Err(format!("unexpected argument {s:?}")),
        }
    }
    let key = key.ok_or_else(|| USAGE.to_string())?;
    let mut client = connect()?;
    let (st, _) = load_strategy(&mut client, &key)?;
    let end = store::price_end(&mut client)
        .map_err(err)?
        .ok_or("no prices: run `oe prices-import` first")?;
    let as_of = as_of.unwrap_or(end);
    let inputs = store::load_candidate_inputs(
        &mut client,
        &store::families_of(&st),
        as_of.add_days(-10),
        as_of,
    )
    .map_err(err)?;
    let (picks, counts) = oe_lab::candidates(&inputs, &st, as_of, 10);
    let tier = store::tier_of(&mut client, &st.hash()).map_err(err)?;
    println!(
        "{} ({}), tier {}, as of {as_of} (prices end {end}): {} pick(s) from {} signals in the last 10 days",
        st.name,
        &st.hash()[..12],
        tier.code(),
        picks.len(),
        counts.signals
    );
    println!(
        "  left out: {} failed the filters, {} the combine rule, {} unpriceable, {} stale prices, {} universe",
        counts.signals - counts.selected,
        counts.combined_out,
        counts.unpriceable,
        counts.stale_prices,
        counts.universe
    );
    for c in &picks {
        println!(
            "  cik {:>10}  known {}  rank {:>12.2}  last {:.2} on {}{}  receipt {}",
            c.issuer_cik,
            c.known_on,
            c.rank_value,
            c.last_close,
            c.last_date,
            c.change_since_entry
                .map(|x| format!("  since entry {}", pct(x)))
                .unwrap_or_else(|| "  (enters at the next close)".into()),
            c.reference
        );
    }
    println!("Based on past filings and your price file. It does not know your finances, taxes or other holdings.");
    Ok(())
}

fn report(argv: &[String]) -> Result<(), String> {
    let [key] = argv else {
        return Err(USAGE.to_string());
    };
    let mut client = connect()?;
    let (st, _) = load_strategy(&mut client, key)?;
    let hash = st.hash();
    let tier = store::tier_of(&mut client, &hash).map_err(err)?;
    let (looks, _) = store::holdout_looks(&mut client, &hash).map_err(err)?;
    let trials = store::trial_count(&mut client).map_err(err)?;
    let dir = PathBuf::from("data/lab").join(&st.name);
    std::fs::create_dir_all(&dir).map_err(err)?;
    let mut md = String::new();
    let _ = writeln!(md, "# {} ({})\n", st.name, &hash[..12]);
    let _ = writeln!(
        md,
        "Tier **{}**. {trials} strategies tried on the development window; the holdout has been looked at {looks} time(s). Method `{}`.\n",
        tier.code(),
        store::METHOD
    );
    for holdout in [false, true] {
        let Some(run) = store::latest_run(&mut client, &hash, holdout).map_err(err)? else {
            continue;
        };
        let j = json::parse(&run.result).map_err(err)?;
        let _ = writeln!(
            md,
            "## {} run {} ({} to {}, prices to {})\n",
            if holdout { "Holdout" } else { "Development" },
            run.run_id,
            run.window_start,
            run.window_end,
            run.price_end
        );
        let _ = writeln!(md, "{}\n", summary(&j));
        let _ = writeln!(md, "| Delisting scenario | Return a year | Excess vs SPY | Max drawdown | Sharpe |\n|---|---:|---:|---:|---:|");
        if let Some(sc) = j.get("scenarios").and_then(Json::as_array) {
            for s in sc {
                let _ = writeln!(
                    md,
                    "| {} | {} | {} | {} | {:.2} |",
                    pct(f(s, &["scenario"])),
                    pct(f(s, &["ann_return"])),
                    pct(f(s, &["excess_vs_spy_ann"])),
                    pct(f(s, &["max_drawdown"])),
                    f(s, &["sharpe"])
                );
            }
        }
        let _ = writeln!(
            md,
            "\n| Year | Strategy | SPY | Placebo | Positions held |\n|---|---:|---:|---:|---:|"
        );
        if let Some(py) = j.get("per_year").and_then(Json::as_array) {
            for y in py {
                let _ = writeln!(
                    md,
                    "| {} | {} | {} | {} | {:.1} |",
                    f(y, &["year"]),
                    pct(f(y, &["strategy"])),
                    pct(f(y, &["spy"])),
                    pct(f(y, &["placebo"])),
                    f(y, &["avg_positions"])
                );
            }
        }
        let c = j.get("counts").and_then(|c| c.get("total"));
        if let Some(c) = c {
            let g = |k: &str| f(c, &[k]) as i64;
            let _ = writeln!(
                md,
                "\nSignals {} of the family, {} selected: {} unpriceable, {} no entry, {} below the universe floors, {} series ended unexplained, {} too recent, {} included at the delisting scenario, {} skipped for no slot, {} already held, {} over the monthly cap, {} entered.\n",
                g("signals"), g("selected"), g("unpriceable"), g("no_entry"), g("universe"),
                g("series_ended"), g("too_recent"), g("scenario"), g("no_slot"), g("already_held"),
                g("month_limit"), g("entered")
            );
        }
        if f(&j, &["fragile_to_delistings"]).is_nan() {
            if let Some(Json::Bool(true)) = j.get("fragile_to_delistings") {
                let _ = writeln!(md, "**Fragile to delistings:** the edge over SPY disappears if delisted companies lose everything.\n");
            }
        }
        if holdout {
            let mut csv =
                String::from("issuer_cik,known_on,entry,exit,band,scenario,net_return,pnl,ref\n");
            if let Some(tr) = j.get("trades").and_then(Json::as_array) {
                for t in tr {
                    let s = |k: &str| t.get(k).and_then(Json::as_str).unwrap_or("").to_string();
                    let _ = writeln!(
                        csv,
                        "{},{},{},{},{},{},{:.6},{:.6},{}",
                        f(t, &["issuer_cik"]),
                        s("known_on"),
                        s("entry"),
                        s("exit"),
                        s("band"),
                        matches!(t.get("scenario"), Some(Json::Bool(true))),
                        f(t, &["net_return"]),
                        f(t, &["pnl"]),
                        s("ref")
                    );
                }
            }
            std::fs::write(dir.join("positions-holdout.csv"), csv).map_err(err)?;
        } else {
            let mut csv =
                String::from("issuer_cik,known_on,entry,exit,band,scenario,net_return,pnl,ref\n");
            if let Some(tr) = j.get("trades").and_then(Json::as_array) {
                for t in tr {
                    let s = |k: &str| t.get(k).and_then(Json::as_str).unwrap_or("").to_string();
                    let _ = writeln!(
                        csv,
                        "{},{},{},{},{},{},{:.6},{:.6},{}",
                        f(t, &["issuer_cik"]),
                        s("known_on"),
                        s("entry"),
                        s("exit"),
                        s("band"),
                        matches!(t.get("scenario"), Some(Json::Bool(true))),
                        f(t, &["net_return"]),
                        f(t, &["pnl"]),
                        s("ref")
                    );
                }
            }
            std::fs::write(dir.join("positions.csv"), csv).map_err(err)?;
        }
    }
    let _ = writeln!(
        md,
        "Based on past filings and your price file. It does not know your finances, taxes or other holdings. Prices are survivors only (Stooq); the delisting scenarios are assumptions, not data."
    );
    std::fs::write(dir.join("report.md"), md).map_err(err)?;
    println!("wrote {}", dir.join("report.md").display());
    let _ = Tier::T0;
    Ok(())
}
