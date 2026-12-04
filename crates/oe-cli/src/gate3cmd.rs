//! `oe gate3-check`: the measurable half of roadmap Gate 3 and the worksheet
//! for the hand check (30 companies against the filings).

use std::fmt::Write as _;
use std::path::Path;

pub const DEFAULT_WORKSHEET: &str = "data/review/gate3-worksheet.tsv";

fn clean(s: &str) -> String {
    s.replace(['\t', '\r', '\n'], " ").trim().to_string()
}

/// `oe gate3-check [--companies 30] [--top 5] [--min-holders 20] [--seed 2026] [--out file]`
pub fn gate3_check(argv: &[String]) -> Result<(), String> {
    let (mut companies, mut top, mut min_holders) = (30i64, 5i64, 20i64);
    let mut seed = "2026".to_string();
    let mut out_path = DEFAULT_WORKSHEET.to_string();
    let mut it = argv.iter();
    while let Some(a) = it.next() {
        let mut num = |name: &str| -> Result<i64, String> {
            let v = it.next().ok_or(format!("{name} needs a number"))?;
            v.parse::<i64>()
                .ok()
                .filter(|n| *n >= 1)
                .ok_or(format!("{name} must be a positive number (got {v:?})"))
        };
        match a.as_str() {
            "--companies" => companies = num("--companies")?,
            "--top" => top = num("--top")?,
            "--min-holders" => min_holders = num("--min-holders")?,
            "--seed" => seed = it.next().ok_or("--seed needs a value")?.clone(),
            "--out" => out_path = it.next().ok_or("--out needs a path")?.clone(),
            other => return Err(format!("unexpected argument {other:?}")),
        }
    }
    let url = std::env::var("DATABASE_URL")
        .map_err(|_| "DATABASE_URL is not set (see `oe db-status`)".to_string())?;
    let mut client = oe_store::connect(&url).map_err(|e| e.to_string())?;
    let Some(c) = oe_store::gate3_coverage(&mut client).map_err(|e| e.to_string())? else {
        return Err("no 13F data loaded (run `oe bulk-13f`)".into());
    };
    let pct = |n: i64| {
        if c.companies > 0 {
            n as f64 * 100.0 / c.companies as f64
        } else {
            0.0
        }
    };
    println!("Gate 3 coverage, latest complete quarter {}", c.period);
    println!("  companies with 13F holders:         {}", c.companies);
    println!(
        "  ... with shares outstanding:        {} ({:.1}%)",
        c.with_outstanding,
        pct(c.with_outstanding)
    );
    println!(
        "  ... share of the held value in them: {:.2}% (the rest: banks that file with their regulators, funds, some foreign issuers)",
        c.value_with_outstanding_pct
    );
    println!(
        "  ... with a name in the directory:   {} ({:.1}%)",
        c.with_name,
        pct(c.with_name)
    );
    println!(
        "  ... also held the quarter before:   {} ({:.1}%): quarterly change possible",
        c.changes_possible,
        pct(c.changes_possible)
    );
    println!(
        "  holder lines with no filing receipt: {}",
        c.lines_without_receipt
    );
    let (first, last) = (c.per_quarter.first(), c.per_quarter.last());
    if let (Some(f), Some(l)) = (first, last) {
        println!(
            "  quarters since 2020: {} loaded ({} to {}; {} to {} companies)",
            c.per_quarter.len(),
            f.0,
            l.0,
            c.per_quarter.iter().map(|p| p.1).min().unwrap_or(0),
            c.per_quarter.iter().map(|p| p.1).max().unwrap_or(0),
        );
    }
    if c.missing_quarters.is_empty() {
        println!("  no quarter missing since 2020-03-31");
    } else {
        println!(
            "  MISSING quarters since 2020-03-31: {}",
            c.missing_quarters.join(", ")
        );
    }

    let lines = oe_store::gate3_sample(&mut client, companies, top, min_holders, &seed)
        .map_err(|e| e.to_string())?;
    let mut buf = String::from(
        "stratum\tcik\tticker\tcompany\tperiod\tholders\tmanager\tmanager_cik\tshares\tprev_shares\toutstanding\toutstanding_as_of\tpct_of_company\treport_url\toutstanding_url\tverdict\tnote\n",
    );
    for l in &lines {
        let report =
            oe_edgar::filing_folder_url(l.manager_cik as u64, &l.report_accession.replace('-', ""));
        let outst = l
            .outstanding_accession
            .as_deref()
            .map(|a| oe_edgar::filing_folder_url(l.cik as u64, &a.replace('-', "")))
            .unwrap_or_default();
        let _ = writeln!(
            buf,
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t\t",
            l.stratum,
            l.cik,
            clean(&l.ticker),
            clean(&l.company),
            l.period,
            l.holders,
            clean(&l.manager),
            l.manager_cik,
            l.shares,
            l.prev_shares.map(|v| v.to_string()).unwrap_or_default(),
            l.outstanding.map(|v| v.to_string()).unwrap_or_default(),
            l.outstanding_as_of.clone().unwrap_or_default(),
            l.pct_of_company
                .map(|v| format!("{v:.4}"))
                .unwrap_or_default(),
            report,
            outst,
        );
    }
    let out = Path::new(&out_path);
    if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    std::fs::write(out, buf).map_err(|e| format!("{out_path}: {e}"))?;
    let n_companies = lines
        .iter()
        .map(|l| l.cik)
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    println!(
        "worksheet: {n_companies} companies, {} lines -> {out_path}",
        lines.len()
    );
    println!(
        "Check each line: the manager's 13F information table shows the shares, the company's cover page shows the shares outstanding, shares / outstanding = pct_of_company. Put OK or a description of the difference in `verdict`."
    );
    Ok(())
}
