//! `oe model-scorecard`: verify a checksummed `oe.tree_ensemble.v1` frozen model
//! artifact in std-only Rust (`oe_model::TreeArtifact`), monitor forward lockbox
//! accumulation without peeking, perform single-look forward lockbox confirmation
//! (`--open-lockbox`), and check post-confirmation rolling 365-day live decay.

use crate::args::folder;
use crate::dbcmd::database_url;
use oe_model::{
    add_days_ymd, ece_and_reliability, fnv1a_64, live_scorecard_no_edge, log_loss, log_loss_skill,
    logit, two_way_bootstrap_skill, LiveQuarter, SkillSummary, TreeArtifact, PROB_EPS,
};
use oe_store::{
    extract_frozen_model_dataset, find_frozen_model, lockbox_opened_by, record_frozen_lockbox_run,
    FrozenCase, FrozenModelDef, FROZEN_MODELS,
};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;

const LIVE_ECE_MIN_CASES: usize = 200;

const USAGE: &str = "usage: oe model-scorecard --list | <name> [--artifact <file>] [--open-lockbox] [--allow-early-open] [--out data/models/scorecards]";

pub fn model_scorecard(args: &[String]) -> Result<(), String> {
    let mut target: Option<String> = None;
    let mut list = false;
    let mut open_lockbox = false;
    let mut allow_early = false;
    let mut artifact_path: Option<PathBuf> = None;
    let mut out_root = PathBuf::from("data/models/scorecards");

    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--list" => list = true,
            "--open-lockbox" => open_lockbox = true,
            "--allow-early-open" => allow_early = true,
            "--artifact" => artifact_path = Some(folder(&mut it, "--artifact")?),
            "--out" => out_root = folder(&mut it, "--out")?,
            s if s.starts_with('-') => return Err(format!("unknown option {s:?} ({USAGE})")),
            s => {
                if target.is_some() {
                    return Err(format!("unexpected extra argument {s:?} ({USAGE})"));
                }
                target = Some(s.to_string());
            }
        }
    }

    if list {
        for m in FROZEN_MODELS {
            println!(
                "{}  method={}  arm={}  feats={}->{}  lockbox={}..{}  sha256={}  artifact={}",
                m.id(),
                m.method,
                m.arm,
                m.base_names.len(),
                m.full_names.len(),
                m.lockbox_start,
                m.lockbox_end,
                &m.spec_sha256()[..12],
                m.default_artifact_path
            );
        }
        return Ok(());
    }

    let Some(name) = target else {
        return Err(format!("expected a frozen model name or --list ({USAGE})"));
    };
    let Some(def) = find_frozen_model(&name) else {
        let names: Vec<String> = FROZEN_MODELS.iter().map(|m| m.id()).collect();
        return Err(format!(
            "unknown frozen model {name:?}; available: {}",
            names.join(", ")
        ));
    };

    let art_path = artifact_path.unwrap_or_else(|| PathBuf::from(def.default_artifact_path));
    let art_text = fs::read_to_string(&art_path).map_err(|e| {
        format!(
            "could not read frozen artifact {} ({e}); freeze it first via `oe model-export --freeze` and `python -m oe_research freeze`",
            art_path.display()
        )
    })?;
    let artifact = TreeArtifact::parse(&art_text).map_err(|e| e.to_string())?;
    artifact
        .verify_for_model(
            &def.id(),
            &def.spec_sha256(),
            def.base_names,
            def.full_names,
            def.lockbox_start,
        )
        .map_err(|e| e.to_string())?;

    let url = database_url()?;
    let mut client = oe_store::connect(&url).map_err(|e| e.to_string())?;
    let already_opened =
        lockbox_opened_by(&mut client, def.name, def.lockbox_start, def.lockbox_end)
            .map_err(|e| e.to_string())?;

    if open_lockbox {
        if let Some(by) = &already_opened {
            return Err(format!(
                "lockbox {}..{} was already opened by {by}; single-look rule forbids opening again (ADR 0016)",
                def.lockbox_start, def.lockbox_end
            ));
        }
    }

    let ds =
        extract_frozen_model_dataset(&mut client, def, None, true).map_err(|e| e.to_string())?;
    let ready_date = add_days_ymd(def.lockbox_end, def.horizon_days);

    // Partition forward cases into lockbox [lockbox_start..=lockbox_end] and post-lockbox (> lockbox_end).
    let lb_cases: Vec<&FrozenCase> = ds
        .rows
        .iter()
        .filter(|r| {
            r.known_on.as_str() >= def.lockbox_start && r.known_on.as_str() <= def.lockbox_end
        })
        .collect();
    let lb_resolved: Vec<&FrozenCase> = lb_cases
        .iter()
        .copied()
        .filter(|r| r.label_resolved)
        .collect();
    let lb_pending = lb_cases.len() - lb_resolved.len();
    let post_resolved: Vec<&FrozenCase> = ds
        .rows
        .iter()
        .filter(|r| r.known_on.as_str() > def.lockbox_end && r.label_resolved)
        .collect();

    let dir = out_root.join(format!("{}.v{}", def.name, def.version));
    fs::create_dir_all(&dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;

    // Score every forward lockbox case to verify the frozen Rust scorer runs cleanly end-to-end.
    let mut all_lb_full_probs = Vec::with_capacity(lb_cases.len());
    let mut all_lb_base_probs = Vec::with_capacity(lb_cases.len());
    for c in &lb_cases {
        all_lb_base_probs.push(
            artifact
                .base_arm
                .predict_proba(&c.base_features)
                .map_err(|e| e.to_string())?,
        );
        all_lb_full_probs.push(
            artifact
                .full_arm
                .predict_proba(&c.full_features)
                .map_err(|e| e.to_string())?,
        );
    }

    if !open_lockbox {
        // ZERO-PEEKING STATUS MODE: never read or print y, LL_skill, AUC, or ECE on an unopened lockbox.
        let issuers: HashSet<i64> = lb_cases.iter().map(|c| c.issuer_cik).collect();
        let mean_p = if all_lb_full_probs.is_empty() {
            None
        } else {
            Some(all_lb_full_probs.iter().sum::<f64>() / all_lb_full_probs.len() as f64)
        };
        let mut live_note =
            String::from("Post-lockbox live decay monitoring begins after lockbox confirmation.");
        if already_opened.is_some() && !post_resolved.is_empty() {
            let (no_edge, quarters, ece_12m) =
                compute_frozen_live_decay(&artifact, &post_resolved, &ds.ledger_date)?;
            live_note = format!(
                "Post-lockbox live cases: {} resolved across {} quarters; rolling 365d ECE={}; no_live_edge={}",
                post_resolved.len(),
                quarters.len(),
                ece_12m.map_or_else(|| "— (<200 cases)".into(), |v| format!("{v:.4}")),
                no_edge
            );
        }

        let md = render_status_md(
            def,
            &artifact,
            &ds.ledger_date,
            &ready_date,
            already_opened.as_deref(),
            lb_cases.len(),
            lb_resolved.len(),
            lb_pending,
            issuers.len(),
            mean_p,
            &live_note,
        );
        fs::write(dir.join("status.md"), &md)
            .map_err(|e| format!("could not write status.md: {e}"))?;
        let json = render_status_json(
            def,
            &artifact,
            &ds.ledger_date,
            &ready_date,
            already_opened.as_deref(),
            &lb_cases,
            issuers.len(),
        );
        fs::write(dir.join("status.json"), &json)
            .map_err(|e| format!("could not write status.json: {e}"))?;

        println!(
            "{}  artifact=OK (sha256={}  trained_through={}  K={})  ledger={}  lockbox={}..{} ({})",
            def.id(),
            &artifact.payload_sha256[..12],
            artifact.trained_through,
            artifact.full_arm.members.len(),
            ds.ledger_date,
            def.lockbox_start,
            def.lockbox_end,
            already_opened
                .as_deref()
                .map_or("CLOSED (unpeeked)", |_| "OPENED"),
        );
        println!(
            "  forward cases so far: {} total ({} resolved, {} pending 30d label, {} issuers)  full window resolves after {}",
            lb_cases.len(),
            lb_resolved.len(),
            lb_pending,
            issuers.len(),
            ready_date
        );
        if let Some(mp) = mean_p {
            println!(
                "  scorer sanity check: mean predicted probability = {mp:.4} (labels untouched)"
            );
        }
        println!("  wrote {}", dir.join("status.md").display());
        return Ok(());
    }

    // SINGLE-LOOK FORWARD LOCKBOX OPENING.
    if ds.ledger_date.as_str() < ready_date.as_str() && !allow_early {
        return Err(format!(
            "forward lockbox {}..{} is not fully resolved until ledger_date >= {} (current ledger_date={}); refusing to spend the single look early (pass --allow-early-open to override intentionally)",
            def.lockbox_start, def.lockbox_end, ready_date, ds.ledger_date
        ));
    }
    if lb_resolved.is_empty() {
        return Err(format!(
            "zero resolved cases in forward lockbox {}..{} at ledger_date {}",
            def.lockbox_start, def.lockbox_end, ds.ledger_date
        ));
    }

    let mut y = Vec::with_capacity(lb_resolved.len());
    let mut p_base = Vec::with_capacity(lb_resolved.len());
    let mut p_full = Vec::with_capacity(lb_resolved.len());
    let mut months = Vec::with_capacity(lb_resolved.len());
    let mut companies = Vec::with_capacity(lb_resolved.len());
    let mut known_days = Vec::with_capacity(lb_resolved.len());
    for c in &lb_resolved {
        y.push(c.y);
        p_base.push(
            artifact
                .base_arm
                .predict_proba(&c.base_features)
                .map_err(|e| e.to_string())?,
        );
        p_full.push(
            artifact
                .full_arm
                .predict_proba(&c.full_features)
                .map_err(|e| e.to_string())?,
        );
        months.push(c.month.clone());
        companies.push(c.issuer_cik);
        known_days.push(c.known_on.as_str());
    }

    let seed = fnv1a_64(&format!("{}|lockbox|{}", def.id(), def.lockbox_start));
    let summary = two_way_bootstrap_skill(&y, &p_full, &p_base, &months, &companies, 1, 1000, seed);
    let cd_skill = company_day_weighted_skill(&y, &p_full, &p_base, &companies, &known_days);
    let (cox_int, cox_slope) = cox_calibration(&y, &p_full);

    let verdict = classify_frozen_verdict(def, &summary, cd_skill, cox_int);
    let (no_live_edge, _, _) = if post_resolved.is_empty() {
        (false, Vec::new(), None)
    } else {
        compute_frozen_live_decay(&artifact, &post_resolved, &ds.ledger_date)?
    };
    let notes = format!(
        "artifact_sha256={} trained_through={} company_day_skill={:+.4} cox_int={} cox_slope={}",
        artifact.payload_sha256,
        artifact.trained_through,
        cd_skill,
        cox_int.map_or_else(|| "nan".into(), |v| format!("{v:+.3}")),
        cox_slope.map_or_else(|| "nan".into(), |v| format!("{v:.3}")),
    );
    let run_id = record_frozen_lockbox_run(
        &mut client,
        &def.id(),
        &def.spec_sha256(),
        def.method,
        def.lockbox_start,
        def.lockbox_end,
        &ds.ledger_date,
        verdict,
        no_live_edge,
        &summary,
        &notes,
    )
    .map_err(|e| e.to_string())?;

    let md = render_lockbox_md(
        def,
        &artifact,
        run_id,
        &ds.ledger_date,
        verdict,
        &summary,
        cd_skill,
        cox_int,
        cox_slope,
    );
    fs::write(dir.join("scorecard.md"), &md)
        .map_err(|e| format!("could not write scorecard.md: {e}"))?;

    println!(
        "{} (run #{})  LOCKBOX OPENED  verdict={}  n={}  LL_skill={:+.4} [{}, {}]  1/cd={:+.4}  ECE={:.4}  Cox_int={}",
        def.id(),
        run_id,
        verdict,
        summary.n,
        summary.ll_skill,
        summary.skill_ci_low.map_or_else(|| "—".into(), |v| format!("{v:+.4}")),
        summary.skill_ci_high.map_or_else(|| "—".into(), |v| format!("{v:+.4}")),
        cd_skill,
        summary.ece,
        cox_int.map_or_else(|| "—".into(), |v| format!("{v:+.3}")),
    );
    Ok(())
}

fn classify_frozen_verdict(
    def: &FrozenModelDef,
    s: &SkillSummary,
    cd_skill: f64,
    cox_int: Option<f64>,
) -> &'static str {
    let ci_pos = s.skill_ci_low.is_some_and(|lo| lo > 0.0);
    let cox_ok = cox_int.is_some_and(|c| c.abs() <= def.max_abs_cox_intercept);
    if s.ll_skill >= def.pass_min_skill
        && ci_pos
        && cd_skill > 0.0
        && s.ece <= def.max_ece
        && cox_ok
    {
        "pass"
    } else if s.ll_skill < def.kill_below_skill || !ci_pos || s.ece > 0.03 {
        "kill"
    } else {
        "not_shown"
    }
}

fn company_day_weighted_skill(
    y: &[bool],
    p_full: &[f64],
    p_base: &[f64],
    companies: &[i64],
    known_days: &[&str],
) -> f64 {
    let mut counts: HashMap<(i64, &str), usize> = HashMap::new();
    for (&c, &d) in companies.iter().zip(known_days.iter()) {
        *counts.entry((c, d)).or_insert(0) += 1;
    }
    let (mut w_sum, mut ll_f, mut ll_b) = (0.0, 0.0, 0.0);
    for i in 0..y.len() {
        let w = 1.0 / (counts[&(companies[i], known_days[i])] as f64);
        let pf = p_full[i].clamp(PROB_EPS, 1.0 - PROB_EPS);
        let pb = p_base[i].clamp(PROB_EPS, 1.0 - PROB_EPS);
        let lf = if y[i] { -pf.ln() } else { -(1.0 - pf).ln() };
        let lb = if y[i] { -pb.ln() } else { -(1.0 - pb).ln() };
        w_sum += w;
        ll_f += w * lf;
        ll_b += w * lb;
    }
    if w_sum <= 0.0 {
        return 0.0;
    }
    log_loss_skill(ll_f / w_sum, ll_b / w_sum)
}

/// Logistic Cox recalibration `logit(y) ~ intercept + slope * logit(p)` via 2×2 Newton-Raphson.
fn cox_calibration(y: &[bool], p: &[f64]) -> (Option<f64>, Option<f64>) {
    let n = y.len();
    if n < 20 {
        return (None, None);
    }
    let pos = y.iter().filter(|&&b| b).count();
    if pos == 0 || pos == n {
        return (None, None);
    }
    let z: Vec<f64> = p
        .iter()
        .map(|&v| logit(v.clamp(PROB_EPS, 1.0 - PROB_EPS)))
        .collect();
    let (mut a, mut b) = (0.0f64, 1.0f64);
    for _ in 0..25 {
        let (mut g0, mut g1, mut h00, mut h01, mut h11) = (0.0, 0.0, 1e-9, 0.0, 1e-9);
        for i in 0..n {
            let eta = (a + b * z[i]).clamp(-30.0, 30.0);
            let q = 1.0 / (1.0 + (-eta).exp());
            let yi = if y[i] { 1.0 } else { 0.0 };
            let r = yi - q;
            let w = q * (1.0 - q);
            g0 += r;
            g1 += r * z[i];
            h00 += w;
            h01 += w * z[i];
            h11 += w * z[i] * z[i];
        }
        let det = h00 * h11 - h01 * h01;
        if det.abs() < 1e-18 {
            return (None, None);
        }
        let da = (h11 * g0 - h01 * g1) / det;
        let db = (-h01 * g0 + h00 * g1) / det;
        a += da;
        b += db;
        if da.abs() + db.abs() < 1e-9 {
            break;
        }
    }
    if a.is_finite() && b.is_finite() {
        (Some(a), Some(b))
    } else {
        (None, None)
    }
}

fn compute_frozen_live_decay(
    artifact: &TreeArtifact,
    post_cases: &[&FrozenCase],
    ledger_date: &str,
) -> Result<(bool, Vec<LiveQuarter>, Option<f64>), String> {
    let rolling_start = add_days_ymd(ledger_date, -365);
    #[derive(Default)]
    struct QuarterAcc {
        y: Vec<bool>,
        pf: Vec<f64>,
        pb: Vec<f64>,
    }
    let mut by_q: BTreeMap<String, QuarterAcc> = BTreeMap::new();
    let mut y_12m = Vec::new();
    let mut p_12m = Vec::new();

    for c in post_cases {
        let pb = artifact
            .base_arm
            .predict_proba(&c.base_features)
            .map_err(|e| e.to_string())?;
        let pf = artifact
            .full_arm
            .predict_proba(&c.full_features)
            .map_err(|e| e.to_string())?;
        let q = month_to_quarter(&c.month);
        let e = by_q.entry(q).or_default();
        e.y.push(c.y);
        e.pf.push(pf);
        e.pb.push(pb);
        if c.known_on.as_str() >= rolling_start.as_str() {
            y_12m.push(c.y);
            p_12m.push(pf);
        }
    }
    let quarters: Vec<LiveQuarter> = by_q
        .into_iter()
        .map(|(quarter, acc)| LiveQuarter {
            quarter,
            n: acc.y.len(),
            ll_model: log_loss(&acc.y, &acc.pf),
            ll_baseline: log_loss(&acc.y, &acc.pb),
            ece: ece_and_reliability(&acc.y, &acc.pf, 10).0,
        })
        .collect();
    let ece_12m = if y_12m.len() >= LIVE_ECE_MIN_CASES {
        Some(ece_and_reliability(&y_12m, &p_12m, 10).0)
    } else {
        None
    };
    let no_edge = live_scorecard_no_edge(&quarters, ece_12m.unwrap_or(0.0));
    Ok((no_edge, quarters, ece_12m))
}

fn month_to_quarter(month: &str) -> String {
    let y = month.get(..4).unwrap_or("1970");
    let m: u32 = month.get(5..7).and_then(|s| s.parse().ok()).unwrap_or(1);
    let q = (m.saturating_sub(1) / 3) + 1;
    format!("{y}Q{q}")
}

#[allow(clippy::too_many_arguments)]
fn render_status_md(
    def: &FrozenModelDef,
    art: &TreeArtifact,
    ledger_date: &str,
    ready_date: &str,
    opened_by: Option<&str>,
    total: usize,
    resolved: usize,
    pending: usize,
    issuers: usize,
    mean_pred: Option<f64>,
    live_note: &str,
) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "# Forward Scorecard Status: `{}`\n", def.id());
    let _ = writeln!(
        s,
        "**Method:** `{}` · **Artifact schema:** `{}` · **Artifact SHA-256:** `{}` · **Spec SHA-256:** `{}`",
        def.method, art.schema, art.payload_sha256, def.spec_sha256()
    );
    let _ = writeln!(
        s,
        "**Trained through:** `{}` (train rows: `{}`, positives: `{}`, K-fold members: `{}`)",
        art.trained_through,
        art.train_rows,
        art.train_positives,
        art.full_arm.members.len()
    );
    let _ = writeln!(
        s,
        "**Forward lockbox:** `{}..{}` · **Full label resolution after:** `{}` · **Ledger date:** `{}`",
        def.lockbox_start, def.lockbox_end, ready_date, ledger_date
    );
    let _ = writeln!(
        s,
        "**Lockbox state:** {}",
        opened_by.map_or_else(
            || "CLOSED (unopened; zero labels inspected to preserve single-look sanctity)".into(),
            |by| format!("OPENED by `{by}`")
        )
    );
    let _ = writeln!(s, "\n## Forward Accumulation\n");
    let _ = writeln!(
        s,
        "- Total forward lockbox cases so far: `{total}` across `{issuers}` issuers"
    );
    let _ = writeln!(
        s,
        "- Label-resolved cases (`known_on + {}d <= {ledger_date}`): `{resolved}`",
        def.horizon_days
    );
    let _ = writeln!(s, "- Pending-label cases: `{pending}`");
    if let Some(mp) = mean_pred {
        let _ = writeln!(
            s,
            "- Frozen Rust scorer sanity check (mean predicted prob, labels untouched): `{mp:.4}`"
        );
    }
    let _ = writeln!(s, "\n## Live Decay Monitoring\n\n{live_note}\n");
    s
}

/// The same readiness facts as `status.md`, for the web app's Research page:
/// counts and dates only, never a label, a score or a skill figure.
fn render_status_json(
    def: &FrozenModelDef,
    art: &TreeArtifact,
    ledger_date: &str,
    ready_date: &str,
    opened_by: Option<&str>,
    cases: &[&FrozenCase],
    issuers: usize,
) -> String {
    use oe_alerts::render::json_string;
    let mut by_month: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for c in cases {
        let e = by_month.entry(c.month.as_str()).or_default();
        e.0 += 1;
        if c.label_resolved {
            e.1 += 1;
        }
    }
    let resolved: usize = by_month.values().map(|v| v.1).sum();
    let months: Vec<String> = by_month
        .iter()
        .map(|(m, (n, r))| {
            format!(
                "{{\"month\":{},\"cases\":{n},\"resolved\":{r}}}",
                json_string(m)
            )
        })
        .collect();
    format!(
        "{{\"schema\":\"oe.forward_status.v1\",\"model_id\":{},\"method\":{},\"spec_sha256\":{},\"artifact_sha256\":{},\"trained_through\":{},\"train_rows\":{},\"train_positives\":{},\"horizon_days\":{},\"lockbox_start\":{},\"lockbox_end\":{},\"ready_after\":{},\"ledger_date\":{},\"opened\":{},\"cases\":{},\"issuers\":{issuers},\"resolved\":{resolved},\"pending\":{},\"by_month\":[{}]}}
",
        json_string(&def.id()),
        json_string(def.method),
        json_string(&def.spec_sha256()),
        json_string(&art.payload_sha256),
        json_string(&art.trained_through),
        art.train_rows,
        art.train_positives,
        def.horizon_days,
        json_string(def.lockbox_start),
        json_string(def.lockbox_end),
        json_string(ready_date),
        json_string(ledger_date),
        opened_by.is_some(),
        cases.len(),
        cases.len() - resolved,
        months.join(","),
    )
}

#[allow(clippy::too_many_arguments)]
fn render_lockbox_md(
    def: &FrozenModelDef,
    art: &TreeArtifact,
    run_id: i64,
    ledger_date: &str,
    verdict: &str,
    s: &SkillSummary,
    cd_skill: f64,
    cox_int: Option<f64>,
    cox_slope: Option<f64>,
) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "# Forward Lockbox Scorecard: `{}` (run #{run_id})\n",
        def.id()
    );
    let _ = writeln!(
        out,
        "**Verdict:** `{verdict}` · **Method:** `{}` · **Artifact SHA-256:** `{}` · **Spec SHA-256:** `{}` · **Ledger:** `{ledger_date}`\n",
        def.method, art.payload_sha256, def.spec_sha256()
    );
    let _ = writeln!(
        out,
        "- Cases: `{}` (positives: `{}`, months: `{}`, companies: `{}`)",
        s.n, s.positives, s.months, s.companies
    );
    let _ = writeln!(
        out,
        "- Matched `LL_skill`: `{:+.4}` (two-way 95% CI `[{}, {}]`) · 1/company-day skill: `{:+.4}`",
        s.ll_skill,
        s.skill_ci_low.map_or_else(|| "—".into(), |v| format!("{v:+.4}")),
        s.skill_ci_high.map_or_else(|| "—".into(), |v| format!("{v:+.4}")),
        cd_skill
    );
    let _ = writeln!(
        out,
        "- ROC AUC: `{}` · Brier skill: `{:+.4}` · 10-bin ECE: `{:.4}` · Cox (intercept, slope): `({}, {})`",
        s.roc_auc.map_or_else(|| "—".into(), |v| format!("{v:.4}")),
        s.brier_skill,
        s.ece,
        cox_int.map_or_else(|| "—".into(), |v| format!("{v:+.3}")),
        cox_slope.map_or_else(|| "—".into(), |v| format!("{v:.3}")),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cox_calibration_recovers_well_calibrated_predictions() {
        let mut y = Vec::new();
        let mut p = Vec::new();
        // Deterministic pseudo-probabilities whose outcomes match the true probability.
        for i in 0..1000usize {
            let prob = 0.1 + 0.8 * ((i % 10) as f64) / 9.0;
            let hit = ((i * 7 + 3) % 100) as f64 / 100.0 < prob;
            p.push(prob);
            y.push(hit);
        }
        let (int, slope) = cox_calibration(&y, &p);
        let a = int.expect("intercept");
        let b = slope.expect("slope");
        assert!(a.abs() < 0.15, "intercept={a}");
        assert!((b - 1.0).abs() < 0.15, "slope={b}");
    }

    #[test]
    fn verdict_enforces_all_pass_gates() {
        let def = &FROZEN_MODELS[0];
        let good = SkillSummary {
            n: 5000,
            positives: 2200,
            months: 12,
            companies: 800,
            ll_baseline: 0.60,
            ll_model: 0.56,
            delta_ll: 0.04,
            delta_ci_low: Some(0.02),
            delta_ci_high: Some(0.06),
            ll_skill: 0.066,
            skill_ci_low: Some(0.03),
            skill_ci_high: Some(0.09),
            brier_baseline: 0.22,
            brier_model: 0.209,
            brier_skill: 0.05,
            roc_auc: Some(0.77),
            ece: 0.015,
        };
        assert_eq!(
            classify_frozen_verdict(def, &good, 0.05, Some(0.08)),
            "pass"
        );
        // Cox intercept breach blocks pass.
        assert_eq!(
            classify_frozen_verdict(def, &good, 0.05, Some(0.35)),
            "not_shown"
        );
        // High ECE triggers kill.
        let mut bad_ece = good.clone();
        bad_ece.ece = 0.035;
        assert_eq!(
            classify_frozen_verdict(def, &bad_ece, 0.05, Some(0.08)),
            "kill"
        );
    }
}
