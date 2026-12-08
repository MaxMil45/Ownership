//! `oe model-train`: run pre-registered research models (ADR 0016), persist
//! `model_run` + `model_score`, and write `data/models/<name>.v<N>/report.md`
//! and `reliability.csv` locally (never committed).

use crate::args::folder;
use crate::dbcmd::database_url;
use oe_model::EvaluationReport;
use oe_store::{find_model, run_model, ModelDef, RunDiagnostics, StoredModelRun, MODELS};
use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;

pub fn model_train(args: &[String]) -> Result<(), String> {
    let mut target: Option<String> = None;
    let mut list = false;
    let mut open_lockbox = false;
    let mut out_root = PathBuf::from("data/models");

    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--list" => list = true,
            "--open-lockbox" => open_lockbox = true,
            "--out" => out_root = folder(&mut it, "--out")?,
            s if s.starts_with('-') => {
                return Err(format!(
                    "unknown option {s:?} (usage: oe model-train --list | <name> [--open-lockbox] [--out <dir>])"
                ));
            }
            s => {
                if target.is_some() {
                    return Err(format!("unexpected extra argument {s:?}"));
                }
                target = Some(s.to_string());
            }
        }
    }

    if list {
        for m in MODELS {
            println!(
                "{}  track={}  method={}  lockbox={}..{}  survivors_only={}  sha256={}",
                m.id(),
                m.track,
                m.method,
                m.lockbox_start,
                m.lockbox_end,
                m.survivors_only,
                &m.spec_sha256()[..12]
            );
        }
        return Ok(());
    }

    let Some(name) = target else {
        return Err(
            "expected a model name or --list (e.g. `oe model-train insider.next_buyer`)".into(),
        );
    };
    let Some(def) = find_model(&name) else {
        let names: Vec<String> = MODELS.iter().map(|m| m.id()).collect();
        return Err(format!(
            "unknown model {name:?}; available: {}",
            names.join(", ")
        ));
    };

    let url = database_url()?;
    let mut client = oe_store::connect(&url).map_err(|e| e.to_string())?;
    let (stored, report, diag) =
        run_model(&mut client, def, open_lockbox).map_err(|e| e.to_string())?;

    let dir = out_root.join(format!("{}.v{}", def.name, def.version));
    fs::create_dir_all(&dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    let report_md = render_report_md(def, &stored, &report, &diag);
    let rel_csv = render_reliability_csv(&report);
    fs::write(dir.join("report.md"), &report_md)
        .map_err(|e| format!("could not write report.md: {e}"))?;
    fs::write(dir.join("reliability.csv"), &rel_csv)
        .map_err(|e| format!("could not write reliability.csv: {e}"))?;

    println!(
        "{} (run #{})  verdict={}  wf_skill={:+.4} ({}/{} folds > 0)  lockbox_opened={}  survivors_only={}",
        stored.model_id,
        stored.run_id,
        stored.verdict,
        report.pooled_walkforward.ll_skill,
        report.positive_folds,
        report.total_folds,
        stored.lockbox_opened,
        stored.survivors_only,
    );
    if let Some(lb) = &report.lockbox {
        println!(
            "  lockbox: n={}  LL_base={:.5}  LL_model={:.5}  LL_skill={:+.4} (CI [{}, {}])  ECE={:.4}",
            lb.n,
            lb.ll_baseline,
            lb.ll_model,
            lb.ll_skill,
            fmt_opt(lb.skill_ci_low),
            fmt_opt(lb.skill_ci_high),
            lb.ece
        );
    }
    if let Some(why) = &report.lockbox_withheld {
        println!("  lockbox kept closed, the spec's condition was not met: {why}");
    }
    println!(
        "  wrote {} and reliability.csv",
        dir.join("report.md").display()
    );
    Ok(())
}

fn fmt_opt(v: Option<f64>) -> String {
    v.map_or_else(|| "—".to_string(), |x| format!("{x:+.4}"))
}

pub fn render_reliability_csv(report: &EvaluationReport) -> String {
    let mut s = String::from("bin,count,mean_pred,mean_obs,min_pred,max_pred\n");
    for b in &report.reliability {
        let _ = writeln!(
            s,
            "{},{},{:.6},{:.6},{:.6},{:.6}",
            b.bin, b.count, b.mean_pred, b.mean_obs, b.min_pred, b.max_pred
        );
    }
    s
}

pub fn render_report_md(
    def: &ModelDef,
    stored: &StoredModelRun,
    report: &EvaluationReport,
    diag: &RunDiagnostics,
) -> String {
    let mut s = String::new();
    let _ = writeln!(
        s,
        "# Research model `{}` (run #{})\n",
        stored.model_id, stored.run_id
    );
    let _ = writeln!(
        s,
        "**Track:** {} · **Method:** `{}` · **Spec SHA-256:** `{}` · **Verdict:** `{}`",
        stored.track, stored.method, stored.spec_sha256, stored.verdict
    );
    if stored.survivors_only {
        let _ = writeln!(
            s,
            "\n> **Survivors only:** evaluated on a price file without delisted securities; cannot be promoted to `pass`."
        );
    }
    if stored.no_live_edge {
        let _ = writeln!(
            s,
            "\n> **No live edge:** rolling live scorecard exceeded the ADR 0016 decay threshold."
        );
    }
    let _ = writeln!(
        s,
        "\n> *What followed similar filings in the past; not a recommendation.*\n"
    );

    let wf = &report.pooled_walkforward;
    let _ = writeln!(s, "## Pooled walk-forward out-of-sample\n");
    let _ = writeln!(
        s,
        "- Cases: {} (positives: {}, months: {}, companies: {})",
        wf.n, wf.positives, wf.months, wf.companies
    );
    let _ = writeln!(
        s,
        "- Log loss: baseline `{:.5}` vs model `{:.5}` (`ΔLL = {:+.5}` nats, `LL_skill = {:+.4}`, two-way CI `[{}, {}]`)",
        wf.ll_baseline,
        wf.ll_model,
        wf.delta_ll,
        wf.ll_skill,
        fmt_opt(wf.skill_ci_low),
        fmt_opt(wf.skill_ci_high),
    );
    let _ = writeln!(
        s,
        "- Brier skill: `{:+.4}` · ROC AUC: `{}` · ECE (10 bins): `{:.4}` · Positive folds: `{}/{}`",
        wf.brier_skill,
        wf.roc_auc.map_or_else(|| "—".into(), |a| format!("{a:.4}")),
        wf.ece,
        report.positive_folds,
        report.total_folds,
    );
    if def.track == 1 {
        let _ = writeln!(
            s,
            "- Form 15/25 deregistrations inside the {}-day label window (kept as `y = 0`, diagnostic only): `{}`",
            def.horizon_days,
            diag.deregistered_30d
        );
        for (name, n) in &diag.counts {
            let _ = writeln!(s, "- {name}: `{n}`");
        }
        if let Some((cases, positives)) = diag.secondary_90d {
            let _ = writeln!(
                s,
                "- Secondary label (90 days, descriptive only, not in the gate): `{positives}` of `{cases}` cases whose window had ended"
            );
        }
    }

    let _ = writeln!(s, "\n## Walk-forward folds\n");
    let _ = writeln!(
        s,
        "| Year | Train | Test | Positives | LL base | LL model | LL skill | Brier skill | AUC | ECE |"
    );
    let _ = writeln!(
        s,
        "| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |"
    );
    for f in &report.folds {
        let _ = writeln!(
            s,
            "| {} | {} | {} | {} | {:.5} | {:.5} | {:+.4} | {:+.4} | {} | {:.4} |",
            f.year,
            f.train_n,
            f.test_n,
            f.positives,
            f.ll_baseline,
            f.ll_model,
            f.ll_skill,
            f.brier_skill,
            f.roc_auc.map_or_else(|| "—".into(), |a| format!("{a:.4}")),
            f.ece,
        );
    }

    let _ = writeln!(
        s,
        "\n## Lockbox (`{}..{}`)\n",
        stored.lockbox_start, stored.lockbox_end
    );
    if let Some(lb) = &report.lockbox {
        let _ = writeln!(
            s,
            "- Cases: {} (positives: {}, months: {}, companies: {})",
            lb.n, lb.positives, lb.months, lb.companies
        );
        let _ = writeln!(
            s,
            "- Log loss: baseline `{:.5}` vs model `{:.5}` (`ΔLL = {:+.5}`, `LL_skill = {:+.4}`, two-way CI `[{}, {}]`)",
            lb.ll_baseline,
            lb.ll_model,
            lb.delta_ll,
            lb.ll_skill,
            fmt_opt(lb.skill_ci_low),
            fmt_opt(lb.skill_ci_high),
        );
        let _ = writeln!(
            s,
            "- Brier skill: `{:+.4}` · ROC AUC: `{}` · ECE: `{:.4}`",
            lb.brier_skill,
            lb.roc_auc.map_or_else(|| "—".into(), |a| format!("{a:.4}")),
            lb.ece,
        );
    } else if let Some(why) = &report.lockbox_withheld {
        let _ = writeln!(
            s,
            "Lockbox kept closed: the spec's condition for opening it was not met ({why}). The window stays unspent."
        );
    } else {
        let _ = writeln!(
            s,
            "Lockbox not opened in this run (re-run with `--open-lockbox` once frozen)."
        );
    }

    let _ = writeln!(
        s,
        "\n## Standardised model weights (λ = {})\n",
        report.final_model.lambda
    );
    match &report.calibrator {
        oe_model::Calibrator::Platt(c) => {
            let _ = writeln!(
                s,
                "Intercept: `{:+.4}` · Platt calibration: `a = {:.4}, b = {:+.4}`\n",
                report.final_model.intercept, c.a, c.b
            );
        }
        oe_model::Calibrator::Isotonic(c) => {
            let _ = writeln!(
                s,
                "Intercept: `{:+.4}` · Isotonic calibration (`{}`): {} blocks, {} raised to keep the map non-decreasing\n",
                report.final_model.intercept,
                stored.method,
                c.blocks.len(),
                c.raised
            );
            let _ = writeln!(
                s,
                "| Block | Mean raw logit | Cases | Positives | Probability |"
            );
            let _ = writeln!(s, "| ---: | ---: | ---: | ---: | ---: |");
            for (i, b) in c.blocks.iter().enumerate() {
                let _ = writeln!(
                    s,
                    "| {} | {:+.3} | {} | {} | {:.4} |",
                    i + 1,
                    b.mean_logit,
                    b.cases,
                    b.positives,
                    b.prob
                );
            }
            let _ = writeln!(s);
        }
    }
    let _ = writeln!(s, "| Feature | Weight | Mean | Std |");
    let _ = writeln!(s, "| --- | ---: | ---: | ---: |");
    for i in 0..report.final_model.feature_names.len() {
        let _ = writeln!(
            s,
            "| `{}` | {:+.4} | {:.4} | {:.4} |",
            report.final_model.feature_names[i],
            report.final_model.weights[i],
            report.final_model.means[i],
            report.final_model.stds[i],
        );
    }
    s
}
