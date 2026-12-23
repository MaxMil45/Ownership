//! `oe study <name>`: one evidence study (roadmap Phase 4, `studies/`).
//! Writes `data/studies/<name>/report.md`, `figures.csv` and `cases.csv`
//! (receipts and statuses, no prices) and stores the run in the database.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use oe_store::{Figure, FigureKind, Range, StudyRun, STUDIES};

fn pct(v: Option<f64>) -> String {
    match v {
        Some(v) if v.is_finite() => {
            let t = format!("{:.1}", v * 100.0);
            if t == "0.0" || t == "-0.0" {
                "0.0%".into()
            } else if v > 0.0 {
                format!("+{t}%")
            } else {
                format!("{t}%")
            }
        }
        _ => "–".into(),
    }
}

fn share(v: Option<f64>) -> String {
    v.filter(|v| v.is_finite())
        .map_or("–".into(), |v| format!("{:.1}%", v * 100.0))
}

fn range(r: Option<Range>, f: fn(Option<f64>) -> String) -> String {
    r.map_or("too few to read".into(), |r| {
        format!(
            "[{}, {}] adj. [{}, {}]",
            f(Some(r.lo)),
            f(Some(r.hi)),
            f(Some(r.adj_lo)),
            f(Some(r.adj_hi))
        )
    })
}

fn csv(s: &str) -> String {
    if s.contains([',', '"', '\n']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn opt_num(v: Option<f64>) -> String {
    v.filter(|v| v.is_finite())
        .map_or(String::new(), |v| format!("{v:.6}"))
}

fn group_table(out: &mut String, figs: &[&Figure], horizon: u32) {
    let _ = writeln!(
        out,
        "| Group | Cases | No series (not in file / mismatch / unchecked / no ticker) | No entry | Too recent | Ended | Delisted 12m | Measured | Median matched excess, 95% and adjusted range | Beat their cell | Median vs SPY | Median return | Sector-matched (n) |"
    );
    let _ = writeln!(
        out,
        "|---|---:|---:|---:|---:|---:|---:|---:|---|---|---:|---:|---|"
    );
    for f in figs
        .iter()
        .filter(|f| f.kind == FigureKind::Group && f.horizon == horizon)
    {
        let c = f.counts;
        let _ = writeln!(
            out,
            "| `{}` | {} | {} ({}/{}/{}/{}) | {} | {} | {} | {} | {} | {} {} | {} {} | {} | {} | {} ({}) |",
            f.grp,
            c.population,
            c.no_series,
            c.not_in_file,
            c.series_mismatch,
            c.series_unchecked,
            c.no_ticker,
            c.no_entry,
            c.too_recent,
            c.ended,
            c.delisted,
            c.measured,
            pct(f.median_m),
            range(f.m_range, pct),
            share(f.share_beat),
            range(f.share_range, share),
            pct(f.median_x),
            pct(f.median_r),
            pct(f.median_sector_m),
            f.sector_n,
        );
    }
}

/// Per group: measured cases, companies, and the largest single company's
/// share (12 months). A diagnostic added after the first runs (2026-12-04):
/// it changes no figure of method@1, but month resampling does not cover
/// many cases of one company, so a group led by one company reads as one.
pub fn concentration_rows(run: &StudyRun) -> Vec<(String, usize, usize, f64, Option<i64>)> {
    use std::collections::BTreeMap;
    let mut order: Vec<String> = run
        .figures
        .iter()
        .filter(|f| f.scenario.is_none() && f.kind == FigureKind::Group && f.horizon == 252)
        .map(|f| f.grp.clone())
        .collect();
    let mut per: BTreeMap<String, BTreeMap<Option<i64>, usize>> = BTreeMap::new();
    for c in &run.cases {
        if !order.contains(&c.grp) {
            order.push(c.grp.clone());
        }
        if c.status == oe_store::CaseStatus::Measured {
            *per.entry(c.grp.clone())
                .or_default()
                .entry(c.issuer_cik)
                .or_default() += 1;
        }
    }
    order
        .into_iter()
        .filter_map(|g| {
            let m = per.get(&g)?;
            let n: usize = m.values().sum();
            let (top_cik, top) = m
                .iter()
                .max_by_key(|(k, v)| (**v, std::cmp::Reverse(**k)))?;
            Some((g, n, m.len(), *top as f64 / n.max(1) as f64, *top_cik))
        })
        .collect()
}

/// method@2: the concentration rule is part of the method, read from the
/// figures (distinct clusters and the largest one's share of measured cases).
fn clusters_table(out: &mut String, run: &StudyRun, unit: &str) {
    let _ = writeln!(
        out,
        "\n## Clusters (method@2)\n\nCluster: **{unit}**. Ranges need 30 measured cases from at least 10 clusters; a finding also needs the largest cluster to hold at most 20% of the group's measured cases.\n"
    );
    let _ = writeln!(
        out,
        "| Group | Measured with a cell | Clusters | Largest cluster's share |"
    );
    let _ = writeln!(out, "|---|---:|---:|---:|");
    for f in run
        .figures
        .iter()
        .filter(|f| f.scenario.is_none() && f.kind == FigureKind::Group && f.horizon == 252)
    {
        let top = f.top_cluster_share;
        let flag = if top.is_some_and(|t| t > oe_store::MAX_CLUSTER_SHARE) {
            " ⚠"
        } else {
            ""
        };
        let _ = writeln!(
            out,
            "| `{}` | {} | {} | {}{flag} |",
            f.grp,
            f.counts.measured - f.counts.no_cell,
            f.clusters,
            share(top)
        );
    }
}

fn concentration(out: &mut String, run: &StudyRun) {
    let _ = writeln!(
        out,
        "\n## Concentration (diagnostic, not a method@1 figure)\n\nResampling by month keeps a month's cases together, not one company's. A group where one company holds a large share of the cases reads mostly as that company.\n"
    );
    let _ = writeln!(
        out,
        "| Group | Measured | Companies | Largest company's share | Its CIK |"
    );
    let _ = writeln!(out, "|---|---:|---:|---:|---:|");
    for (g, n, companies, top, cik) in concentration_rows(run) {
        let flag = if top >= 0.2 { " ⚠" } else { "" };
        let _ = writeln!(
            out,
            "| `{g}` | {n} | {companies} | {:.1}%{flag} | {} |",
            top * 100.0,
            cik.map_or("–".into(), |c| c.to_string())
        );
    }
}

/// `method@3` -> `3`: the number in the method file's name (`studies/method.v3.md`).
fn method_version(method: &str) -> &str {
    method.rsplit('@').next().unwrap_or("1")
}

/// method@4: the survivorship sensitivity. Writes one table per scenario and returns the lines
/// for the Reading section: which base findings stand under all three scenarios, and which
/// figures are sensitive to delistings.
fn sensitivity_section(out: &mut String, run: &StudyRun, two_way: bool) -> Vec<String> {
    let scenarios: Vec<&str> = {
        let mut v: Vec<&str> = Vec::new();
        for f in run.figures.iter().filter_map(|f| f.scenario.as_deref()) {
            if !v.contains(&f) {
                v.push(f);
            }
        }
        v
    };
    if scenarios.is_empty() {
        return Vec::new();
    }
    let base = |kind: FigureKind, grp: &str| {
        run.figures
            .iter()
            .find(|f| f.scenario.is_none() && f.horizon == 252 && f.kind == kind && f.grp == grp)
    };
    let _ = writeln!(
        out,
        "\n## Survivorship sensitivity (method@4, 12 months)\n\nCases that are not measured, whose company was delisted within 365 days (Form 25, Form 15, 8-K Item 3.01 or 1.03), get an assumed return for the whole 252 days, matched on SPY's entry month alone. A scenario never creates a finding; it shows how far the delisted cases could move a figure.\n"
    );
    let mut notes = Vec::new();
    let mut stands: Vec<(String, bool)> = Vec::new();
    for sc in &scenarios {
        let _ = writeln!(out, "### Assumed return `{sc}`\n");
        let _ = writeln!(
            out,
            "| Group or contrast | Added cases | Measured | Median matched excess, 95% and adjusted range | Base reading |"
        );
        let _ = writeln!(out, "|---|---:|---:|---|---|");
        for f in run
            .figures
            .iter()
            .filter(|f| f.scenario.as_deref() == Some(*sc) && f.horizon == 252)
        {
            let b = base(f.kind, &f.grp);
            let added = if f.kind == FigureKind::Group {
                b.map_or("–".to_string(), |b| {
                    f.counts
                        .measured
                        .saturating_sub(b.counts.measured)
                        .to_string()
                })
            } else {
                "–".to_string()
            };
            let (f_find, b_find) = (
                f.is_finding(two_way),
                b.is_some_and(|b| b.is_finding(two_way)),
            );
            let f_out = f.m_range.is_some_and(|r| r.adjusted_excludes_zero());
            let b_out = b.is_some_and(|b| b.m_range.is_some_and(|r| r.adjusted_excludes_zero()));
            let tag = if f_out != b_out {
                notes.push(format!(
                    "* `{}` is sensitive to delistings: under {} the adjusted range {} zero, in the base figure it {}.",
                    f.grp,
                    sc,
                    if f_out { "leaves out" } else { "includes" },
                    if b_out { "leaves it out" } else { "includes it" }
                ));
                "sensitive to delistings"
            } else {
                "same reading"
            };
            if b_find {
                match stands.iter_mut().find(|(g, _)| *g == f.grp) {
                    Some(e) => e.1 &= f_find,
                    None => stands.push((f.grp.clone(), f_find)),
                }
            }
            let _ = writeln!(
                out,
                "| `{}` | {} | {} | {} {} | {} |",
                f.grp,
                added,
                f.counts.measured,
                pct(f.median_m),
                range(f.m_range, pct),
                tag
            );
        }
        let _ = writeln!(out);
    }
    for (g, ok) in stands {
        notes.push(if ok {
            format!("* `{g}`: the base finding also holds under every scenario.")
        } else {
            format!("* `{g}`: the base finding does not hold under every scenario; read it as sensitive to delistings.")
        });
    }
    if notes.is_empty() {
        notes.push(
            "* Survivorship: no figure changes its reading under any of the three delisting scenarios.".to_string(),
        );
    }
    notes
}

/// The report, `report.md`.
pub fn report(run: &StudyRun) -> String {
    let mut out = String::new();
    let figs: Vec<&Figure> = run
        .figures
        .iter()
        .filter(|f| f.scenario.is_none())
        .collect();
    let _ = writeln!(out, "# Study `{}`: results\n", run.study_id);
    let two_way = run.cluster.is_some();
    let _ = writeln!(
        out,
        "History, not advice: what happened after these filings in the past, among companies in the price file. Method `{}` (`studies/method.v{}.md`), spec `studies/specs/{}.md` (SHA-256 `{}`).\n",
        run.method,
        method_version(&run.method),
        run.study_id.replace('@', ".v"),
        run.spec_sha256
    );
    let _ = writeln!(
        out,
        "Run {}: ledger to {}, prices to {}, {} bootstrap draws by entry month{} (seed {}), {:.0} s.\n",
        run.run_id,
        run.ledger_date.as_deref().unwrap_or("?"),
        run.price_end,
        run.draws,
        run.cluster
            .as_deref()
            .map_or(String::new(), |c| format!(" and {c}")),
        run.seed,
        run.seconds
    );
    let _ = writeln!(
        out,
        "**{} comparisons** (groups + contrasts): with this many, about {:.1} of the plain 95% ranges would leave out zero by chance alone. A finding is claimed only when the adjusted range (each at {:.2}%) leaves out zero{}.\n",
        run.comparisons,
        0.05 * run.comparisons as f64,
        100.0 - 5.0 / run.comparisons.max(1) as f64,
        if two_way {
            " and no single cluster holds over 20% of the cases"
        } else {
            ""
        }
    );
    let _ = writeln!(out, "## 12 months (252 trading days, primary)\n");
    group_table(&mut out, &figs, 252);
    let _ = writeln!(out, "\n## Contrasts (median matched excess at 252 days)\n");
    let _ = writeln!(out, "| Contrast | Difference | 95% and adjusted range |");
    let _ = writeln!(out, "|---|---:|---|");
    for f in figs.iter().filter(|f| f.kind == FigureKind::Contrast) {
        let _ = writeln!(
            out,
            "| `{}` | {} | {} |",
            f.grp,
            pct(f.median_m),
            range(f.m_range, pct)
        );
    }
    let _ = writeln!(out, "\n## 3 months (63 trading days, secondary)\n");
    let _ = writeln!(
        out,
        "At 63 days, \"too recent\" means an entry within 92 days of the price file's end, and \"ended\" a series without a close 63 trading days after entry.\n"
    );
    group_table(&mut out, &figs, 63);
    match run.cluster.as_deref() {
        Some(unit) => clusters_table(&mut out, run, unit),
        None => concentration(&mut out, run),
    }
    let _ = writeln!(out, "\n## Cases that ended before 12 months\n");
    for f in figs
        .iter()
        .filter(|f| f.kind == FigureKind::Group && f.horizon == 252 && f.counts.ended > 0)
    {
        let _ = writeln!(
            out,
            "* `{}`: {} ended ({:.1}% of those old enough); median 3-month return of the {} with one: {}",
            f.grp,
            f.counts.ended,
            100.0 * f.counts.ended as f64 / (f.counts.ended + f.counts.measured).max(1) as f64,
            f.ended_r63_n,
            pct(f.ended_median_r63)
        );
    }
    let no_cell: u64 = figs
        .iter()
        .filter(|f| f.kind == FigureKind::Group)
        .map(|f| f.counts.no_cell)
        .sum();
    if no_cell > 0 {
        let _ = writeln!(
            out,
            "\n{no_cell} measured case(s) had no yardstick cell for their month and are left out of the matched figures."
        );
    }
    let sensitive = sensitivity_section(&mut out, run, two_way);
    let _ = writeln!(out, "\n## Reading\n");
    let mut any = false;
    for f in figs.iter().filter(|f| f.horizon == 252) {
        let Some(r) = f.m_range else { continue };
        if f.is_finding(two_way) {
            any = true;
            let _ = writeln!(
                out,
                "* `{}`: median matched excess {} at 12 months; the adjusted range [{}, {}] leaves out zero.",
                f.grp,
                pct(f.median_m),
                pct(Some(r.adj_lo)),
                pct(Some(r.adj_hi))
            );
        } else if f.is_concentrated(two_way) {
            let _ = writeln!(
                out,
                "* `{}`: the adjusted range [{}, {}] leaves out zero, but one cluster holds {} of the cases: concentrated, not a finding (method@2).",
                f.grp,
                pct(Some(r.adj_lo)),
                pct(Some(r.adj_hi)),
                share(f.top_cluster_share)
            );
        }
    }
    if !any {
        let _ = writeln!(
            out,
            "* No group or contrast differs from its yardstick by more than chance allows (adjusted ranges)."
        );
    }
    for line in sensitive {
        let _ = writeln!(out, "{line}");
    }
    if run.survivors_only {
        let _ = writeln!(
            out,
            "\n**Survivorship notice (survivors only):** Return figures are computed on a price file that omits delisted securities (Stooq). They describe surviving series only and cannot be read as unbiased full-market returns."
        );
    }
    let _ = writeln!(
        out,
        "\nThe spec's own expectations and caveats are in the spec file; this report adds none. Cases with their receipts: `cases.csv`."
    );
    out
}

/// `figures.csv`: one line per figure.
pub fn figures_csv(run: &StudyRun) -> String {
    let mut out = String::from(
        "study,kind,group,horizon,population,no_series,not_in_file,series_mismatch,series_unchecked,no_ticker,no_entry,too_recent,ended,delisted,measured,no_cell,median_m,m_lo,m_hi,m_adj_lo,m_adj_hi,share_beat,share_lo,share_hi,share_adj_lo,share_adj_hi,median_x,median_r,median_sector_m,sector_n,clusters,top_cluster_share,survivors_only,scenario\n",
    );
    for f in &run.figures {
        let c = f.counts;
        let r = |r: Option<Range>| -> [String; 4] {
            match r {
                Some(r) => [
                    opt_num(Some(r.lo)),
                    opt_num(Some(r.hi)),
                    opt_num(Some(r.adj_lo)),
                    opt_num(Some(r.adj_hi)),
                ],
                None => Default::default(),
            }
        };
        let [ml, mh, mal, mah] = r(f.m_range);
        let [sl, sh, sal, sah] = r(f.share_range);
        let _ = writeln!(
            out,
            "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
            run.study_id,
            if f.kind == FigureKind::Group {
                "group"
            } else {
                "contrast"
            },
            csv(&f.grp),
            f.horizon,
            c.population,
            c.no_series,
            c.not_in_file,
            c.series_mismatch,
            c.series_unchecked,
            c.no_ticker,
            c.no_entry,
            c.too_recent,
            c.ended,
            c.delisted,
            c.measured,
            c.no_cell,
            opt_num(f.median_m),
            ml,
            mh,
            mal,
            mah,
            opt_num(f.share_beat),
            sl,
            sh,
            sal,
            sah,
            opt_num(f.median_x),
            opt_num(f.median_r),
            opt_num(f.median_sector_m),
            f.sector_n,
            f.clusters,
            opt_num(f.top_cluster_share),
            run.survivors_only,
            f.scenario.as_deref().map_or(String::new(), csv)
        );
    }
    out
}

/// `cases.csv`: receipts and statuses, no prices or returns.
pub fn cases_csv(run: &StudyRun) -> String {
    let mut out = String::from(
        "group,kind,ref,issuer_cik,known_on,entry_day,status_252,size_band,receipt,cluster\n",
    );
    for c in &run.cases {
        let _ = writeln!(
            out,
            "{},{},{},{},{},{},{},{},{},{}",
            csv(&c.grp),
            c.kind,
            csv(&c.reference),
            c.issuer_cik.map_or(String::new(), |v| v.to_string()),
            c.known_on,
            c.entry_day.as_deref().unwrap_or(""),
            c.status.as_str(),
            c.size_band.as_deref().unwrap_or(""),
            c.receipt.as_deref().unwrap_or(""),
            csv(c.cluster.as_deref().unwrap_or(""))
        );
    }
    out
}

fn write_all(dir: &Path, run: &StudyRun) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for (name, text) in [
        ("report.md", report(run)),
        ("figures.csv", figures_csv(run)),
        ("cases.csv", cases_csv(run)),
    ] {
        let p = dir.join(name);
        std::fs::write(&p, text).map_err(|e| format!("{}: {e}", p.display()))?;
    }
    Ok(())
}

/// `oe study --list` | `oe study <name>|all [--out dir]` | `oe study verify [<name>|all]`
pub fn study(argv: &[String]) -> Result<(), String> {
    let mut name: Option<String> = None;
    let mut verify = false;
    let mut out_root = PathBuf::from("data/studies");
    let mut it = argv.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--list" => {
                for d in STUDIES {
                    println!(
                        "{:<45} {} groups, {} contrast(s), {}",
                        d.id(),
                        d.groups.len(),
                        d.contrasts.len(),
                        d.method
                    );
                }
                return Ok(());
            }
            "--out" => out_root = PathBuf::from(it.next().ok_or("--out needs a folder")?),
            s if s.starts_with('-') => return Err(format!("unexpected argument {s:?}")),
            "verify" if name.is_none() && !verify => verify = true,
            s if name.is_none() => name = Some(s.to_string()),
            s => return Err(format!("unexpected argument {s:?}")),
        }
    }
    let name = match (name, verify) {
        (Some(n), _) => n,
        (None, true) => "all".to_string(),
        (None, false) => return Err("which study? (oe study --list)".to_string()),
    };
    let defs: Vec<&oe_store::StudyDef> = if name == "all" {
        STUDIES.iter().collect()
    } else {
        vec![oe_store::find_study(&name).ok_or(format!("no study {name:?} (oe study --list)"))?]
    };
    let url = std::env::var("DATABASE_URL")
        .map_err(|_| "DATABASE_URL is not set (see `oe db-status`)".to_string())?;
    let mut client = oe_store::connect(&url).map_err(|e| e.to_string())?;
    let yard = oe_store::load_yardstick(&mut client).map_err(|e| e.to_string())?;
    if verify {
        return verify_all(&mut client, &defs, &yard);
    }
    let many = defs.len() > 1;
    let mut failed: Vec<String> = Vec::new();
    for def in defs {
        let run = match oe_store::run_study_with_yardstick(&mut client, def, 2000, &yard) {
            Ok(run) => run,
            Err(e) if many => {
                // The other studies still run; this one is named at the end.
                eprintln!("{e}");
                failed.push(def.id());
                continue;
            }
            Err(e) => return Err(e.to_string()),
        };
        let dir = out_root.join(format!("{}.v{}", def.name, def.version));
        write_all(&dir, &run)?;
        println!(
            "{} (run {}, {:.0} s, {} cases, prices to {}):",
            run.study_id,
            run.run_id,
            run.seconds,
            run.cases.len(),
            run.price_end
        );
        for f in run
            .figures
            .iter()
            .filter(|f| f.scenario.is_none() && f.horizon == 252)
        {
            println!(
                "  {:<32} measured {:>7}  median {:>7}  {}",
                f.grp,
                f.counts.measured,
                pct(f.median_m),
                range(f.m_range, pct)
            );
        }
        println!("  report: {}", dir.join("report.md").display());
    }
    if !failed.is_empty() {
        return Err(format!("not run: {}", failed.join(", ")));
    }
    Ok(())
}

/// `oe study verify`: recompute each study on the current ledger and prices and compare with its
/// stored run (roadmap Gate 4). Prints one line per study; fails if any does not reproduce.
fn verify_all(
    client: &mut oe_store::Client,
    defs: &[&oe_store::StudyDef],
    yard: &oe_store::Yardstick,
) -> Result<(), String> {
    use oe_store::Verification as V;
    let mut failed = 0usize;
    for def in defs {
        let v = oe_store::verify_study(client, def, yard).map_err(|e| e.to_string())?;
        match &v {
            V::Same { figures, cases } => println!(
                "{:<45} same: {figures} figures and {cases} cases identical",
                def.id()
            ),
            V::NoStoredRun => println!("{:<45} FAIL: never run (oe study {})", def.id(), def.id()),
            V::SpecChanged { .. } => println!(
                "{:<45} FAIL: the spec changed since the stored run; a changed spec is a new version",
                def.id()
            ),
            V::Stale {
                stored_ledger,
                stored_price_end,
                ledger,
                price_end,
            } => println!(
                "{:<45} not compared: ledger {} -> {}, prices {} -> {}; run `oe study {}` first",
                def.id(),
                stored_ledger.as_deref().unwrap_or("-"),
                ledger.as_deref().unwrap_or("-"),
                stored_price_end,
                price_end,
                def.id()
            ),
            V::Differs(lines) => {
                println!("{:<45} FAIL: {} difference(s)", def.id(), lines.len());
                for l in lines.iter().take(5) {
                    println!("    {l}");
                }
            }
        }
        if v.is_failure() {
            failed += 1;
        }
    }
    if failed > 0 {
        return Err(format!(
            "{failed} stud{} did not reproduce",
            if failed == 1 { "y" } else { "ies" }
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_names_the_method_file_of_its_own_version() {
        assert_eq!(method_version("method@1"), "1");
        assert_eq!(method_version("method@2"), "2");
        assert_eq!(method_version("method@3"), "3");
    }

    #[test]
    fn every_figure_shows_its_count_and_a_range_or_the_reason_for_none() {
        use oe_store::{Counts, Figure, FigureKind, Range};
        let fig = |grp: &str, range: Option<Range>| Figure {
            scenario: None,
            kind: FigureKind::Group,
            grp: grp.into(),
            horizon: 252,
            counts: Counts {
                population: 120,
                measured: 7,
                ..Counts::default()
            },
            median_m: Some(0.05),
            m_range: range,
            share_beat: Some(0.5),
            share_range: range,
            median_x: Some(0.01),
            median_r: Some(0.02),
            median_sector_m: None,
            sector_n: 0,
            ended_median_r63: None,
            ended_r63_n: 0,
            clusters: 3,
            top_cluster_share: Some(0.4),
        };
        let run = oe_store::StudyRun {
            run_id: 1,
            study_id: "x.y@1".into(),
            method: "method@3".into(),
            spec_sha256: "0".repeat(64),
            ledger_date: Some("2026-01-01".into()),
            price_end: "2026-01-01".into(),
            draws: 10,
            seed: 1,
            comparisons: 2,
            cluster: Some("company".into()),
            seconds: 0.0,
            figures: vec![
                fig("few", None),
                fig(
                    "ranged",
                    Some(Range {
                        lo: -0.1,
                        hi: 0.1,
                        adj_lo: -0.2,
                        adj_hi: 0.2,
                    }),
                ),
            ],
            cases: vec![],
            run_at: String::new(),
            survivors_only: true,
        };
        let md = report(&run);
        assert!(md.contains("`studies/method.v3.md`"), "{md}");
        for grp in ["few", "ranged"] {
            let line = md
                .lines()
                .find(|l| l.starts_with(&format!("| `{grp}`")))
                .unwrap();
            assert!(line.contains("120") && line.contains(" 7 "), "{line}");
        }
        let few = md.lines().find(|l| l.starts_with("| `few`")).unwrap();
        assert!(few.contains("too few to read"), "{few}");
        let ranged = md.lines().find(|l| l.starts_with("| `ranged`")).unwrap();
        assert!(ranged.contains("adj. ["), "{ranged}");
    }

    #[test]
    fn percentages_read_plainly() {
        assert_eq!(pct(Some(0.1234)), "+12.3%");
        assert_eq!(pct(Some(-0.05)), "-5.0%");
        assert_eq!(pct(Some(-0.00001)), "0.0%");
        assert_eq!(pct(None), "–");
        assert_eq!(share(Some(0.5)), "50.0%");
        assert_eq!(csv("a,b"), "\"a,b\"");
    }
}
