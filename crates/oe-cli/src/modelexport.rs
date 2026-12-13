//! `oe model-export`: write a pre-registered model's cases and features for the
//! research playground (`research/`, `docs/plans/research-program.md`).
//!
//! The export never holds a case on or after the model's lockbox start, opened or
//! not, so nothing downstream can evaluate on a lockbox. It also carries the Rust
//! walk-forward probabilities of both logistic arms (the reference arms) and their
//! fold figures, so Python learners are compared like for like. Price models are
//! refused: prices stay on this computer (ADR 0003).

use crate::args::folder;
use crate::dbcmd::database_url;
use oe_alerts::render::json_string;
use oe_model::{evaluate_model, EvaluationReport, Sample, SignConstraint, SkillSummary};
use oe_store::{
    extract_frozen_model_dataset, extract_round2_dataset, find_frozen_model, find_model,
    load_model_dataset, FrozenDataset, ModelDef, Round2Dataset, Round2Target, FROZEN_MODELS,
    MODELS,
};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs;
use std::io::{BufWriter, Write as _};
use std::path::{Path, PathBuf};

const USAGE: &str =
    "usage: oe model-export <name>... | --all | --round2 | --freeze | --sequences <round2 folder> [--out data/research/exports]";

pub fn model_export(args: &[String]) -> Result<(), String> {
    let mut names: Vec<String> = Vec::new();
    let mut all = false;
    let mut round2 = false;
    let mut freeze = false;
    let mut sequences: Option<PathBuf> = None;
    let mut out_root: Option<PathBuf> = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--all" => all = true,
            "--round2" => round2 = true,
            "--freeze" => freeze = true,
            "--sequences" => sequences = Some(folder(&mut it, "--sequences")?),
            "--out" => out_root = Some(folder(&mut it, "--out")?),
            s if s.starts_with('-') => return Err(format!("unknown option {s:?} ({USAGE})")),
            s => names.push(s.to_string()),
        }
    }
    if let Some(dir) = sequences {
        let root = out_root.unwrap_or_else(|| PathBuf::from("data/research/exports_seq"));
        return crate::seqexport::export_sequences(&dir, &root);
    }
    if freeze {
        let root = out_root.unwrap_or_else(|| PathBuf::from("data/research/exports_freeze"));
        return export_freeze(&names, &root);
    }
    if round2 {
        let root = out_root.unwrap_or_else(|| PathBuf::from("data/research/exports_r2"));
        return export_round2(&names, &root);
    }
    let out_root = out_root.unwrap_or_else(|| PathBuf::from("data/research/exports"));
    let defs: Vec<&'static ModelDef> = if all {
        // The latest version of each exportable model.
        let mut latest: Vec<&'static ModelDef> = Vec::new();
        for m in MODELS.iter().filter(|m| exportable(m).is_ok()) {
            match latest.iter_mut().find(|l| l.name == m.name) {
                Some(l) if l.version < m.version => *l = m,
                Some(_) => {}
                None => latest.push(m),
            }
        }
        latest
    } else {
        if names.is_empty() {
            return Err(format!("expected a model name or --all ({USAGE})"));
        }
        names
            .iter()
            .map(|n| find_model(n).ok_or_else(|| format!("unknown model {n:?}")))
            .collect::<Result<_, _>>()?
    };
    for d in &defs {
        exportable(d)?;
    }

    let url = database_url()?;
    let mut client = oe_store::connect(&url).map_err(|e| e.to_string())?;
    for def in defs {
        let started = std::time::Instant::now();
        let mut ds = load_model_dataset(&mut client, def).map_err(|e| e.to_string())?;
        let total = ds.samples.len();
        let mut kept: Vec<Sample> = std::mem::take(&mut ds.samples)
            .into_iter()
            .filter(|s| s.known_on.as_str() < def.lockbox_start)
            .collect();
        kept.sort_by(|a, b| {
            a.known_on
                .cmp(&b.known_on)
                .then_with(|| a.case_ref.cmp(&b.case_ref))
        });
        let dropped = total - kept.len();
        let report = evaluate_model(
            &kept,
            ds.base_names,
            ds.base_constraints,
            ds.full_names,
            ds.full_constraints,
            &def.eval_config(),
            false,
        );
        let dir = out_root.join(format!("{}.v{}", def.name, def.version));
        fs::create_dir_all(&dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
        write_data_csv(&dir.join("data.csv"), &kept, &report)?;
        let meta = render_meta(def, &ds, &kept, dropped, &report);
        fs::write(dir.join("meta.json"), meta)
            .map_err(|e| format!("could not write meta.json: {e}"))?;
        let price_cols: Vec<&str> = ds
            .full_names
            .iter()
            .copied()
            .filter(|n| is_price_derived(def.name, n))
            .collect();
        if !price_cols.is_empty() {
            eprintln!(
                "warning: {} has price-derived feature(s) {:?}; strip them before uploading off this machine (ADR 0003)",
                def.id(),
                price_cols
            );
        }
        println!(
            "{}: {} cases ({} positive), {} on or after the lockbox start {} left out, reference wf_skill={:+.4}, {:.1} s -> {}",
            def.id(),
            kept.len(),
            kept.iter().filter(|s| s.y).count(),
            dropped,
            def.lockbox_start,
            report.pooled_walkforward.ll_skill,
            started.elapsed().as_secs_f64(),
            dir.display()
        );
    }
    Ok(())
}

fn export_round2(names: &[String], out_root: &Path) -> Result<(), String> {
    let targets: Vec<Round2Target> = if names.is_empty() {
        Round2Target::ALL.to_vec()
    } else {
        names
            .iter()
            .map(|n| match n.as_str() {
                "next_buyer" | "insider.next_buyer" => Ok(Round2Target::NextBuyer),
                "sale_follows_notice" | "insider.sale_follows_notice" => {
                    Ok(Round2Target::SaleFollowsNotice)
                }
                "distress" | "company.distress" => Ok(Round2Target::Distress),
                other => Err(format!(
                    "unknown Round 2 target {other:?} (expected next_buyer, sale_follows_notice, or distress)"
                )),
            })
            .collect::<Result<_, _>>()?
    };
    let url = database_url()?;
    let mut client = oe_store::connect(&url).map_err(|e| e.to_string())?;
    for target in targets {
        let started = std::time::Instant::now();
        let ds =
            extract_round2_dataset(&mut client, target, None, false).map_err(|e| e.to_string())?;
        let dir = out_root.join(format!("{}.r2", target.name()));
        fs::create_dir_all(&dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
        write_round2_csv(&dir.join("data.csv"), &ds)?;
        let meta = render_round2_meta(&ds);
        fs::write(dir.join("meta.json"), meta)
            .map_err(|e| format!("could not write meta.json: {e}"))?;
        let pos = ds.rows.iter().filter(|r| r.y).count();
        println!(
            "r2 {}: {} cases ({} positive), {} pure-SEC features, lockbox < {}, {:.1} s -> {}",
            target.name(),
            ds.rows.len(),
            pos,
            ds.all_names.len(),
            target.lockbox_start(),
            started.elapsed().as_secs_f64(),
            dir.display()
        );
    }
    Ok(())
}

fn export_freeze(names: &[String], out_root: &Path) -> Result<(), String> {
    let defs: Vec<&'static oe_store::FrozenModelDef> = if names.is_empty() {
        FROZEN_MODELS
            .iter()
            .filter(|m| m.retired.is_none())
            .collect()
    } else {
        names
            .iter()
            .map(|n| find_frozen_model(n).ok_or_else(|| format!("unknown frozen model {n:?}")))
            .collect::<Result<_, _>>()?
    };
    let url = database_url()?;
    let mut client = oe_store::connect(&url).map_err(|e| e.to_string())?;
    for def in defs {
        let started = std::time::Instant::now();
        let ds = extract_frozen_model_dataset(&mut client, def, None, false)
            .map_err(|e| e.to_string())?;
        let dir = out_root.join(format!("{}.v{}", def.name, def.version));
        fs::create_dir_all(&dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
        write_freeze_csv(&dir.join("data.csv"), &ds)?;
        let meta = render_freeze_meta(&ds);
        fs::write(dir.join("meta.json"), meta)
            .map_err(|e| format!("could not write meta.json: {e}"))?;
        let pos = ds.rows.iter().filter(|r| r.y).count();
        let max_d = ds.rows.last().map_or("none", |r| r.known_on.as_str());
        println!(
            "freeze {}: {} cases ({} positive), {}->{} pure-SEC features, max_known_on={} < lockbox {}, {:.1} s -> {}",
            def.id(),
            ds.rows.len(),
            pos,
            def.base_names.len(),
            def.full_names.len(),
            max_d,
            def.lockbox_start,
            started.elapsed().as_secs_f64(),
            dir.display()
        );
    }
    Ok(())
}

fn write_freeze_csv(path: &Path, ds: &FrozenDataset) -> Result<(), String> {
    let file = fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut w = BufWriter::new(file);
    let mut header = String::from("case_ref,issuer_cik,known_on,month,y");
    for i in 0..ds.def.full_names.len() {
        let _ = write!(header, ",x{i}");
    }
    let io = |e: std::io::Error| format!("{}: {e}", path.display());
    writeln!(w, "{header}").map_err(io)?;
    for r in &ds.rows {
        let mut line = format!(
            "{},{},{},{},{}",
            csv_field(&r.case_ref),
            r.issuer_cik,
            r.known_on,
            r.month,
            u8::from(r.y)
        );
        for &v in &r.full_features {
            line.push(',');
            line.push_str(&num(v));
        }
        writeln!(w, "{line}").map_err(io)?;
    }
    w.flush().map_err(io)
}

fn render_freeze_meta(ds: &FrozenDataset) -> String {
    let d = ds.def;
    let feats: Vec<String> = d
        .full_names
        .iter()
        .enumerate()
        .map(|(i, n)| {
            format!(
                "{{\"column\":\"x{i}\",\"name\":{},\"price_derived\":false}}",
                json_string(n)
            )
        })
        .collect();
    let base_cols: Vec<String> = d
        .base_names
        .iter()
        .filter_map(|&n| d.full_names.iter().position(|&x| x == n))
        .map(|i| format!("\"x{i}\""))
        .collect();
    let extra_cols: Vec<String> = d
        .full_names
        .iter()
        .enumerate()
        .filter(|(_, &n)| !d.base_names.contains(&n))
        .map(|(i, _)| format!("\"x{i}\""))
        .collect();
    format!(
        "{{\n\"schema\":\"round2.v1\",\n\"target\":{},\n\"model_id\":{},\n\"spec_sha256\":{},\n\"method\":{},\n\"freeze_arm\":{},\n\"default_artifact_path\":{},\n\"track\":1,\n\"survivors_only\":false,\n\"horizon_days\":{},\n\"embargo_days\":{},\n\"walkforward_years\":[],\n\"min_positive_folds\":0,\n\"max_ece\":{},\n\"lockbox_start\":\"{}\",\n\"lockbox_end\":\"{}\",\n\"ledger_date\":{},\n\"rows\":{},\n\"positives\":{},\n\"base_columns\":[{}],\n\"r1_columns\":[{}],\n\"r2_groups\":{{{}:[{}]}},\n\"features\":[{}]\n}}\n",
        json_string(d.target.name()),
        json_string(&d.id()),
        json_string(&d.spec_sha256()),
        json_string(d.method),
        json_string(d.arm),
        json_string(d.default_artifact_path),
        d.horizon_days,
        d.embargo_days,
        num(d.max_ece),
        d.lockbox_start,
        d.lockbox_end,
        json_string(&ds.ledger_date),
        ds.rows.len(),
        ds.rows.iter().filter(|r| r.y).count(),
        base_cols.join(","),
        base_cols.join(","),
        json_string(d.arm),
        extra_cols.join(","),
        feats.join(","),
    )
}

fn write_round2_csv(path: &Path, ds: &Round2Dataset) -> Result<(), String> {
    let file = fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut w = BufWriter::new(file);
    let mut header = String::from("case_ref,issuer_cik,known_on,month,y");
    for i in 0..ds.all_names.len() {
        let _ = write!(header, ",x{i}");
    }
    let io = |e: std::io::Error| format!("{}: {e}", path.display());
    writeln!(w, "{header}").map_err(io)?;
    for r in &ds.rows {
        let mut line = format!(
            "{},{},{},{},{}",
            csv_field(&r.case_ref),
            r.issuer_cik,
            r.known_on,
            r.month,
            u8::from(r.y)
        );
        for &v in &r.features {
            line.push(',');
            line.push_str(&num(v));
        }
        writeln!(w, "{line}").map_err(io)?;
    }
    w.flush().map_err(io)
}

fn render_round2_meta(ds: &Round2Dataset) -> String {
    let t = ds.target;
    let years: Vec<String> = t
        .walkforward_years()
        .iter()
        .map(|y| y.to_string())
        .collect();
    let feats: Vec<String> = ds
        .all_names
        .iter()
        .enumerate()
        .map(|(i, n)| {
            format!(
                "{{\"column\":\"x{i}\",\"name\":{},\"price_derived\":false}}",
                json_string(n)
            )
        })
        .collect();
    let cols_of = |names: &[&str]| -> String {
        let mut out = Vec::with_capacity(names.len());
        for &n in names {
            if let Some(idx) = ds.all_names.iter().position(|&x| x == n) {
                out.push(format!("\"x{idx}\""));
            }
        }
        format!("[{}]", out.join(","))
    };
    let groups: Vec<String> = ds
        .r2_groups
        .iter()
        .map(|(gname, cols)| format!("{}:{}", json_string(gname), cols_of(cols)))
        .collect();
    format!(
        "{{\n\"schema\":\"round2.v1\",\n\"target\":{},\n\"model_id\":{},\n\"track\":1,\n\"survivors_only\":false,\n\"horizon_days\":{},\n\"embargo_days\":{},\n\"walkforward_years\":[{}],\n\"min_positive_folds\":{},\n\"max_ece\":0.02,\n\"lockbox_start\":\"{}\",\n\"ledger_date\":{},\n\"rows\":{},\n\"positives\":{},\n\"base_columns\":{},\n\"r1_columns\":{},\n\"r2_groups\":{{{}}},\n\"features\":[{}]\n}}\n",
        json_string(t.name()),
        json_string(t.model_id()),
        t.horizon_days(),
        t.embargo_days(),
        years.join(","),
        t.min_positive_folds(),
        t.lockbox_start(),
        json_string(&ds.ledger_date),
        ds.rows.len(),
        ds.rows.iter().filter(|r| r.y).count(),
        cols_of(&ds.base_names),
        cols_of(&ds.r1_names),
        groups.join(","),
        feats.join(","),
    )
}

/// Price models are never exported (ADR 0003); the reason otherwise.
fn exportable(def: &ModelDef) -> Result<(), String> {
    if def.survivors_only || def.track == 2 {
        return Err(format!(
            "{} reads prices; price models are not exported (prices stay on this computer, ADR 0003)",
            def.id()
        ));
    }
    Ok(())
}

fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// Shortest text that reads back to the same `f64` (`nan`/`inf` spelled as Python reads them).
fn num(v: f64) -> String {
    if v.is_nan() {
        "nan".into()
    } else if v.is_infinite() {
        if v > 0.0 { "inf" } else { "-inf" }.into()
    } else {
        format!("{v}")
    }
}

fn write_data_csv(path: &Path, kept: &[Sample], report: &EvaluationReport) -> Result<(), String> {
    let wf: HashMap<&str, (&str, f64, f64)> = report
        .predictions
        .iter()
        .filter_map(|p| {
            p.split
                .strip_prefix("wf_")
                .map(|y| (p.case_ref.as_str(), (y, p.base_prob, p.prob)))
        })
        .collect();
    let base_n = kept.first().map_or(0, |s| s.base_features.len());
    let full_n = kept.first().map_or(0, |s| s.full_features.len());
    let file = fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut w = BufWriter::new(file);
    let mut header =
        String::from("case_ref,issuer_cik,known_on,month,y,wf_year,p_base_ref,p_full_ref");
    for i in 0..base_n {
        let _ = write!(header, ",b{i}");
    }
    for i in 0..full_n {
        let _ = write!(header, ",f{i}");
    }
    let io = |e: std::io::Error| format!("{}: {e}", path.display());
    writeln!(w, "{header}").map_err(io)?;
    for s in kept {
        let mut line = format!(
            "{},{},{},{},{}",
            csv_field(&s.case_ref),
            s.issuer_cik,
            s.known_on,
            s.month,
            u8::from(s.y)
        );
        match wf.get(s.case_ref.as_str()) {
            Some((year, pb, pm)) => {
                let _ = write!(line, ",{year},{},{}", num(*pb), num(*pm));
            }
            None => line.push_str(",,,"),
        }
        for v in s.base_features.iter().chain(s.full_features.iter()) {
            line.push(',');
            line.push_str(&num(*v));
        }
        writeln!(w, "{line}").map_err(io)?;
    }
    w.flush().map_err(io)
}

/// True when a feature column in a Track 1 model reads local price tables (e.g. Stooq
/// `price_daily` via `size_band_ord` in `insider.next_buyer@1`). Marked in `meta.json` so
/// downstream runners strip it before any remote upload (ADR 0003).
fn is_price_derived(model_name: &str, feature_name: &str) -> bool {
    matches!(
        (model_name, feature_name),
        ("insider.next_buyer", "size_band_ord")
    )
}

fn features_json(
    model_name: &str,
    names: &[&str],
    constraints: &[SignConstraint],
    prefix: char,
) -> String {
    let items: Vec<String> = names
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let c = constraints.get(i).copied().unwrap_or(SignConstraint::Any);
            let pd = is_price_derived(model_name, n);
            format!(
                "{{\"column\":\"{prefix}{i}\",\"name\":{},\"constraint\":\"{}\",\"price_derived\":{pd}}}",
                json_string(n),
                c.as_str()
            )
        })
        .collect();
    format!("[{}]", items.join(","))
}

fn opt(v: Option<f64>) -> String {
    v.map_or_else(|| "null".into(), num)
}

fn summary_json(s: &SkillSummary) -> String {
    format!(
        "{{\"n\":{},\"positives\":{},\"months\":{},\"companies\":{},\"ll_baseline\":{},\"ll_model\":{},\"ll_skill\":{},\"skill_ci_low\":{},\"skill_ci_high\":{},\"brier_skill\":{},\"roc_auc\":{},\"ece\":{}}}",
        s.n,
        s.positives,
        s.months,
        s.companies,
        num(s.ll_baseline),
        num(s.ll_model),
        num(s.ll_skill),
        opt(s.skill_ci_low),
        opt(s.skill_ci_high),
        num(s.brier_skill),
        opt(s.roc_auc),
        num(s.ece)
    )
}

fn render_meta(
    def: &ModelDef,
    ds: &oe_store::ModelDataset,
    kept: &[Sample],
    dropped: usize,
    report: &EvaluationReport,
) -> String {
    let years: Vec<String> = def
        .walkforward_years
        .iter()
        .map(|y| y.to_string())
        .collect();
    let folds: Vec<String> = report
        .folds
        .iter()
        .map(|f| {
            format!(
                "{{\"year\":{},\"train_n\":{},\"test_n\":{},\"positives\":{},\"ll_baseline\":{},\"ll_model\":{},\"ll_skill\":{},\"brier_skill\":{},\"roc_auc\":{},\"ece\":{}}}",
                f.year,
                f.train_n,
                f.test_n,
                f.positives,
                num(f.ll_baseline),
                num(f.ll_model),
                num(f.ll_skill),
                num(f.brier_skill),
                opt(f.roc_auc),
                num(f.ece)
            )
        })
        .collect();
    let calibration = if def.method == oe_store::MODEL_METHOD_V2 {
        "isotonic"
    } else {
        "platt"
    };
    format!(
        "{{\n\"model_id\":{},\n\"name\":{},\n\"version\":{},\n\"track\":{},\n\"method\":{},\n\"calibration\":\"{calibration}\",\n\"spec_sha256\":\"{}\",\n\"horizon_days\":{},\n\"embargo_days\":{},\n\"walkforward_years\":[{}],\n\"k_comparisons\":{},\n\"min_positive_folds\":{},\n\"max_ece\":{},\n\"lockbox_start\":\"{}\",\n\"lockbox_end\":\"{}\",\n\"ledger_date\":{},\n\"rows\":{},\n\"positives\":{},\n\"left_out_lockbox_and_later\":{},\n\"base_features\":{},\n\"full_features\":{},\n\"reference\":{{\"folds\":[{}],\"pooled\":{},\"positive_folds\":{},\"total_folds\":{}}}\n}}\n",
        json_string(&def.id()),
        json_string(def.name),
        def.version,
        def.track,
        json_string(def.method),
        def.spec_sha256(),
        def.horizon_days,
        def.embargo_days,
        years.join(","),
        def.k_comparisons,
        def.min_positive_folds,
        num(def.max_ece),
        def.lockbox_start,
        def.lockbox_end,
        ds.ledger_date
            .as_deref()
            .map_or_else(|| "null".into(), json_string),
        kept.len(),
        kept.iter().filter(|s| s.y).count(),
        dropped,
        features_json(def.name, ds.base_names, ds.base_constraints, 'b'),
        features_json(def.name, ds.full_names, ds.full_constraints, 'f'),
        folds.join(","),
        summary_json(&report.pooled_walkforward),
        report.positive_folds,
        report.total_folds,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_back_exactly_and_fields_are_quoted() {
        for v in [0.1, 1.0 / 3.0, -2.5e-12, 123456789.125] {
            assert_eq!(num(v).parse::<f64>().unwrap(), v);
        }
        assert_eq!(num(f64::NAN), "nan");
        assert_eq!(csv_field("a,b"), "\"a,b\"");
        assert_eq!(csv_field("1234:2020-01-01"), "1234:2020-01-01");
    }

    #[test]
    fn price_models_are_never_exported() {
        for m in MODELS {
            assert_eq!(exportable(m).is_err(), m.track == 2 || m.survivors_only);
        }
        assert!(MODELS.iter().any(|m| exportable(m).is_err()));
    }

    #[test]
    fn price_derived_features_are_flagged_in_metadata() {
        assert!(is_price_derived("insider.next_buyer", "size_band_ord"));
        assert!(!is_price_derived(
            "insider.next_buyer",
            "prior_90d_other_buyers"
        ));
        assert!(!is_price_derived(
            "insider.sale_follows_notice",
            "log_notice_value"
        ));
        assert!(!is_price_derived("company.bankruptcy", "log_assets"));
    }
}
