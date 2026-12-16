//! `oe model-scorecard`: verify a checksummed `oe.tree_ensemble.v1` frozen model
//! artifact and its committed freeze registration in std-only Rust, log every
//! forward case's prediction once in the append-only hash-chained
//! `forward_prediction` table, and open the forward lockbox once under the
//! `model_method@4` rules (`models/method.v4.md`): readiness date with the
//! completeness lag, ledger coverage, chain and re-score checks, log deadline
//! and log coverage. No label is read before the opening.

use crate::args::folder;
use crate::dbcmd::database_url;
use oe_model::{
    add_days_ymd, decode_features, ece_and_reliability, encode_features, fnv1a_64,
    live_scorecard_no_edge, log_coverage_ok, log_loss, log_loss_skill, logged_in_time, logit,
    missing_business_days, two_way_bootstrap_skill, verify_chain, FreezeRegistration, LiveQuarter,
    SkillSummary, TreeArtifact, PROB_EPS,
};
use oe_store::Client;
use oe_store::{
    append_forward_predictions, filing_days, filing_items_through, find_frozen_model, forward_log,
    lockbox_opened_by, record_frozen_lockbox_run, FrozenCase, FrozenModelDef, NewPrediction,
    StoredPrediction, FROZEN_MODELS,
};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

const LIVE_ECE_MIN_CASES: usize = 200;
const ANCHORS: &str = "models/forward/anchors.tsv";
/// Logged probabilities must re-score to within this (`model_method@4` §3.4).
const RESCORE_TOLERANCE: f64 = 1e-12;

const USAGE: &str = "usage: oe model-scorecard --list | --all | <name> [--artifact <file>] [--register] [--anchor] [--open-lockbox] [--out data/models/scorecards]";

struct Opts {
    artifact: Option<PathBuf>,
    register: bool,
    anchor: bool,
    open_lockbox: bool,
    out_root: PathBuf,
}

pub fn model_scorecard(args: &[String]) -> Result<(), String> {
    let mut target: Option<String> = None;
    let mut list = false;
    let mut all = false;
    let mut o = Opts {
        artifact: None,
        register: false,
        anchor: false,
        open_lockbox: false,
        out_root: PathBuf::from("data/models/scorecards"),
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--list" => list = true,
            "--all" => all = true,
            "--register" => o.register = true,
            "--anchor" => o.anchor = true,
            "--open-lockbox" => o.open_lockbox = true,
            "--artifact" => o.artifact = Some(folder(&mut it, "--artifact")?),
            "--out" => o.out_root = folder(&mut it, "--out")?,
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
            let reg = match (m.registration, m.retired) {
                (_, Some(_)) => "retired".to_string(),
                (Some(text), None) => FreezeRegistration::parse(text).map_or_else(
                    || "unregistered".to_string(),
                    |r| {
                        format!(
                            "registered {} sha256={}",
                            r.frozen_on,
                            &r.artifact_sha256[..12]
                        )
                    },
                ),
                (None, None) => "no registration".to_string(),
            };
            println!(
                "{}  method={}  feats={}->{}  lockbox={}..{}  spec={}  {}",
                m.id(),
                m.method,
                m.base_names.len(),
                m.full_names.len(),
                m.lockbox_start,
                m.lockbox_end,
                &m.spec_sha256()[..12],
                reg
            );
        }
        return Ok(());
    }

    if all {
        if o.register || o.open_lockbox || o.artifact.is_some() {
            return Err("--all only logs and writes status (with --anchor if given)".into());
        }
        let mut client = oe_store::connect(&database_url()?).map_err(|e| e.to_string())?;
        for def in FROZEN_MODELS.iter().filter(|m| m.retired.is_none()) {
            let path = PathBuf::from(def.default_artifact_path);
            if !path.exists()
                || def
                    .registration
                    .and_then(FreezeRegistration::parse)
                    .is_none()
            {
                println!(
                    "{}: not frozen and registered yet; nothing logged",
                    def.id()
                );
                continue;
            }
            status_and_log(&mut client, def, &path, &o)?;
        }
        return Ok(());
    }

    let Some(name) = target else {
        return Err(format!(
            "expected a frozen model name, --all or --list ({USAGE})"
        ));
    };
    let Some(def) = find_frozen_model(&name) else {
        let names: Vec<String> = FROZEN_MODELS.iter().map(|m| m.id()).collect();
        return Err(format!(
            "unknown frozen model {name:?}; available: {}",
            names.join(", ")
        ));
    };
    if let Some(why) = def.retired {
        return Err(format!("{} is {why}", def.id()));
    }
    let art_path = o
        .artifact
        .clone()
        .unwrap_or_else(|| PathBuf::from(def.default_artifact_path));
    let mut client = oe_store::connect(&database_url()?).map_err(|e| e.to_string())?;
    if o.register {
        return register(&mut client, def, &art_path);
    }
    if o.open_lockbox {
        return open_lockbox(&mut client, def, &art_path, &o);
    }
    status_and_log(&mut client, def, &art_path, &o)
}

fn load_artifact(def: &FrozenModelDef, path: &Path) -> Result<TreeArtifact, String> {
    let text = fs::read_to_string(path).map_err(|e| {
        format!(
            "could not read frozen artifact {} ({e}); freeze it first via `oe model-export --freeze {}` and `python -m oe_research freeze`",
            path.display(),
            def.id()
        )
    })?;
    let artifact = TreeArtifact::parse(&text).map_err(|e| e.to_string())?;
    artifact
        .verify_for_model(
            &def.id(),
            &def.spec_sha256(),
            def.base_names,
            def.full_names,
            def.lockbox_start,
        )
        .map_err(|e| e.to_string())?;
    if artifact.method != def.method {
        return Err(format!(
            "artifact method {} differs from the spec's {}",
            artifact.method, def.method
        ));
    }
    Ok(artifact)
}

/// The committed registration, checked against the artifact (§3.1).
fn registered(def: &FrozenModelDef, art: &TreeArtifact) -> Result<FreezeRegistration, String> {
    let reg = def
        .registration
        .and_then(FreezeRegistration::parse)
        .ok_or_else(|| {
            format!(
                "{} has no committed freeze registration; run `oe model-scorecard {} --register`, commit models/frozen/{}.v{}.freeze before {}, and rebuild",
                def.id(),
                def.id(),
                def.name,
                def.version,
                def.lockbox_start
            )
        })?;
    reg.check(&art.payload_sha256, &art.trained_through, def.lockbox_start)
        .map_err(|e| format!("{}: {e}", def.id()))?;
    Ok(reg)
}

fn today_eastern(client: &mut Client) -> Result<String, String> {
    client
        .query_one(
            "SELECT ((now() AT TIME ZONE 'America/New_York')::date)::text",
            &[],
        )
        .map(|r| r.get(0))
        .map_err(|e| e.to_string())
}

fn register(client: &mut Client, def: &FrozenModelDef, art_path: &Path) -> Result<(), String> {
    let art = load_artifact(def, art_path)?;
    if let Some(r) = def.registration.and_then(FreezeRegistration::parse) {
        return Err(format!(
            "{} is already registered (frozen_on {}, sha256 {}); a new artifact needs a new model version",
            def.id(),
            r.frozen_on,
            r.artifact_sha256
        ));
    }
    let today = today_eastern(client)?;
    if today.as_str() >= def.lockbox_start {
        return Err(format!(
            "today ({today}) is not before the window start {}; too late to register this version",
            def.lockbox_start
        ));
    }
    let reg = FreezeRegistration {
        artifact_sha256: art.payload_sha256.clone(),
        frozen_on: today,
        trained_through: art.trained_through.clone(),
    };
    let path = PathBuf::from(format!(
        "models/frozen/{}.v{}.freeze",
        def.name, def.version
    ));
    fs::write(&path, reg.render()).map_err(|e| format!("{}: {e}", path.display()))?;
    println!(
        "wrote {} (sha256 {}, trained_through {}); commit and push it before {}, then rebuild oe",
        path.display(),
        reg.artifact_sha256,
        reg.trained_through,
        def.lockbox_start
    );
    Ok(())
}

fn predict(art: &TreeArtifact, base: &[f64], full: &[f64]) -> Result<(f64, f64), String> {
    Ok((
        art.base_arm
            .predict_proba(base)
            .map_err(|e| e.to_string())?,
        art.full_arm
            .predict_proba(full)
            .map_err(|e| e.to_string())?,
    ))
}

/// Log counts for the status files: (logged, logged in time, late, chain head).
struct LogSummary {
    logged: usize,
    in_time: usize,
    late: usize,
    head: String,
}

fn summarize_log(def: &FrozenModelDef, log: &[StoredPrediction]) -> Result<LogSummary, String> {
    let (n, head) = verify_chain(
        log.iter()
            .map(|s| (&s.row, s.prev_hash.as_str(), s.row_hash.as_str())),
    )
    .map_err(|e| format!("{}: prediction log broken: {e}", def.id()))?;
    let in_time = log
        .iter()
        .filter(|s| logged_in_time(&s.row.known_on, &s.logged_on, def.log_deadline_days))
        .count();
    Ok(LogSummary {
        logged: n,
        in_time,
        late: n - in_time,
        head,
    })
}

fn status_and_log(
    client: &mut Client,
    def: &'static FrozenModelDef,
    art_path: &Path,
    o: &Opts,
) -> Result<(), String> {
    let artifact = load_artifact(def, art_path)?;
    let reg = registered(def, &artifact)?;
    let already_opened = lockbox_opened_by(client, def.name, def.lockbox_start, def.lockbox_end)
        .map_err(|e| e.to_string())?;
    let ds = oe_store::extract_frozen_model_dataset_since(
        client,
        def,
        None,
        true,
        Some(def.lockbox_start),
    )
    .map_err(|e| e.to_string())?;
    let ready_date = add_days_ymd(
        def.lockbox_end,
        def.horizon_days + def.completeness_lag_days,
    );

    // Log every window case not logged yet whose inputs are current (8-K items
    // through the day before `known_on`): features and probabilities only.
    let items_through = filing_items_through(client).map_err(|e| e.to_string())?;
    let window: Vec<&FrozenCase> = ds
        .rows
        .iter()
        .filter(|r| {
            r.known_on.as_str() >= def.lockbox_start && r.known_on.as_str() <= def.lockbox_end
        })
        .collect();
    let mut fresh = Vec::with_capacity(window.len());
    let mut waiting = 0usize;
    for c in &window {
        let current = items_through
            .as_deref()
            .is_some_and(|d| add_days_ymd(&c.known_on, -1).as_str() <= d);
        if !current {
            waiting += 1;
            continue;
        }
        let (p_base, p_full) = predict(&artifact, &c.base_features, &c.full_features)?;
        fresh.push(NewPrediction {
            case_ref: c.case_ref.clone(),
            known_on: c.known_on.clone(),
            issuer_cik: c.issuer_cik,
            month: c.month.clone(),
            base_features: encode_features(&c.base_features),
            full_features: encode_features(&c.full_features),
            p_base,
            p_full,
        });
    }
    let added = append_forward_predictions(client, &def.id(), &artifact.payload_sha256, &fresh)
        .map_err(|e| e.to_string())?;
    let log = forward_log(client, &def.id()).map_err(|e| e.to_string())?;
    let sum = summarize_log(def, &log)?;
    let issuers: HashSet<i64> = log.iter().map(|s| s.row.issuer_cik).collect();
    let resolved = window.iter().filter(|c| c.label_resolved).count();

    let mut live_note =
        String::from("Post-lockbox live decay monitoring begins after lockbox confirmation.");
    if already_opened.is_some() {
        let post: Vec<&FrozenCase> = ds
            .rows
            .iter()
            .filter(|r| r.known_on.as_str() > def.lockbox_end && r.label_resolved)
            .collect();
        if !post.is_empty() {
            let (no_edge, quarters, ece_12m) =
                compute_frozen_live_decay(&artifact, &post, &ds.ledger_date)?;
            live_note = format!(
                "Post-lockbox live cases: {} resolved across {} quarters; rolling 365d ECE={}; no_live_edge={}",
                post.len(),
                quarters.len(),
                ece_12m.map_or_else(|| "— (<200 cases)".into(), |v| format!("{v:.4}")),
                no_edge
            );
        }
    }

    let dir = o.out_root.join(format!("{}.v{}", def.name, def.version));
    fs::create_dir_all(&dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    let md = render_status_md(
        def,
        &artifact,
        &reg,
        &ds.ledger_date,
        &ready_date,
        already_opened.as_deref(),
        &sum,
        resolved,
        issuers.len(),
        &live_note,
    );
    fs::write(dir.join("status.md"), &md).map_err(|e| format!("could not write status.md: {e}"))?;
    let json = render_status_json(
        def,
        &artifact,
        &ds.ledger_date,
        &ready_date,
        already_opened.as_deref(),
        &log,
        &sum,
        issuers.len(),
    );
    fs::write(dir.join("status.json"), &json)
        .map_err(|e| format!("could not write status.json: {e}"))?;

    println!(
        "{}  artifact OK (sha256 {}, registered {}, trained_through {})  ledger {}  window {}..{} {}",
        def.id(),
        &artifact.payload_sha256[..12],
        reg.frozen_on,
        artifact.trained_through,
        ds.ledger_date,
        def.lockbox_start,
        def.lockbox_end,
        already_opened.as_deref().map_or("CLOSED", |_| "OPENED"),
    );
    println!(
        "  log: {} logged (+{added} now), {} in time, {} late, {} issuers; {waiting} waiting for 8-K items (through {}); chain head {}; opens after {}",
        sum.logged,
        sum.in_time,
        sum.late,
        issuers.len(),
        items_through.as_deref().unwrap_or("none"),
        &sum.head[..16],
        ready_date
    );
    if o.anchor {
        let today = today_eastern(client)?;
        if let Some(parent) = Path::new(ANCHORS).parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let new_file = !Path::new(ANCHORS).exists();
        let mut f = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(ANCHORS)
            .map_err(|e| format!("{ANCHORS}: {e}"))?;
        if new_file {
            writeln!(f, "date\tmodel\tlogged\tchain_head").map_err(|e| e.to_string())?;
        }
        writeln!(f, "{today}\t{}\t{}\t{}", def.id(), sum.logged, sum.head)
            .map_err(|e| e.to_string())?;
        println!("  anchor appended to {ANCHORS} (commit it to timestamp the log)");
    }
    Ok(())
}

fn open_lockbox(
    client: &mut Client,
    def: &'static FrozenModelDef,
    art_path: &Path,
    o: &Opts,
) -> Result<(), String> {
    let artifact = load_artifact(def, art_path)?;
    registered(def, &artifact)?;
    if let Some(by) = lockbox_opened_by(client, def.name, def.lockbox_start, def.lockbox_end)
        .map_err(|e| e.to_string())?
    {
        return Err(format!(
            "lockbox {}..{} was already opened by {by}; single-look rule forbids opening again (ADR 0016)",
            def.lockbox_start, def.lockbox_end
        ));
    }
    let ds = oe_store::extract_frozen_model_dataset_since(
        client,
        def,
        None,
        true,
        Some(def.lockbox_start),
    )
    .map_err(|e| e.to_string())?;

    // §3.3 readiness and coverage: refusing here does not spend the look.
    let ready_date = add_days_ymd(
        def.lockbox_end,
        def.horizon_days + def.completeness_lag_days,
    );
    if ds.ledger_date.as_str() < ready_date.as_str() {
        return Err(format!(
            "the window {}..{} opens only when the ledger reaches {ready_date} (now {}); there is no early opening",
            def.lockbox_start, def.lockbox_end, ds.ledger_date
        ));
    }
    let cover_to = add_days_ymd(def.lockbox_end, def.horizon_days);
    for forms in def.coverage_forms {
        let have =
            filing_days(client, def.lockbox_start, &cover_to, forms).map_err(|e| e.to_string())?;
        let missing = missing_business_days(def.lockbox_start, &cover_to, &have);
        if !missing.is_empty() {
            return Err(format!(
                "ledger coverage check failed: no Form {} on {} business day(s): {}; load them first (the look is not spent)",
                forms.join("/"),
                missing.len(),
                missing.join(", ")
            ));
        }
    }

    // §3.4 log integrity: chain and re-score, before any label is read.
    let log = forward_log(client, &def.id()).map_err(|e| e.to_string())?;
    let sum = summarize_log(def, &log)?;
    for s in &log {
        if s.row.artifact_sha256 != artifact.payload_sha256 {
            return Err(format!(
                "log row {} was scored by another artifact ({})",
                s.row.seq, s.row.artifact_sha256
            ));
        }
        let base = decode_features(&s.row.base_features)?;
        let full = decode_features(&s.row.full_features)?;
        let (pb, pf) = predict(&artifact, &base, &full)?;
        if (pb - s.row.p_base).abs() > RESCORE_TOLERANCE
            || (pf - s.row.p_full).abs() > RESCORE_TOLERANCE
        {
            return Err(format!(
                "log row {} does not re-score to its logged probabilities",
                s.row.seq
            ));
        }
    }

    // Evaluation set: logged in time ∩ resolved in the current extraction.
    let extracted: HashMap<&str, &FrozenCase> = ds
        .rows
        .iter()
        .filter(|r| {
            r.label_resolved
                && r.known_on.as_str() >= def.lockbox_start
                && r.known_on.as_str() <= def.lockbox_end
        })
        .map(|r| (r.case_ref.as_str(), r))
        .collect();
    let in_time: Vec<&StoredPrediction> = log
        .iter()
        .filter(|s| {
            s.row.known_on.as_str() >= def.lockbox_start
                && s.row.known_on.as_str() <= def.lockbox_end
                && logged_in_time(&s.row.known_on, &s.logged_on, def.log_deadline_days)
        })
        .collect();
    let mut y = Vec::new();
    let mut p_base = Vec::new();
    let mut p_full = Vec::new();
    let mut months = Vec::new();
    let mut companies = Vec::new();
    let mut known_days = Vec::new();
    for s in &in_time {
        if let Some(c) = extracted.get(s.row.case_ref.as_str()) {
            y.push(c.y);
            p_base.push(s.row.p_base);
            p_full.push(s.row.p_full);
            months.push(s.row.month.clone());
            companies.push(s.row.issuer_cik);
            known_days.push(s.row.known_on.as_str());
        }
    }
    if y.is_empty() {
        return Err(format!(
            "no case is both logged in time and resolved in {}..{} (look not spent)",
            def.lockbox_start, def.lockbox_end
        ));
    }
    let coverage_ok = log_coverage_ok(y.len(), extracted.len(), in_time.len());

    let seed = fnv1a_64(&format!("{}|lockbox|{}", def.id(), def.lockbox_start));
    let summary = two_way_bootstrap_skill(&y, &p_full, &p_base, &months, &companies, 1, 1000, seed);
    let cd_skill = company_day_weighted_skill(&y, &p_full, &p_base, &companies, &known_days);
    let (cox_int, cox_slope) = cox_calibration(&y, &p_full);
    let verdict = if coverage_ok {
        classify_frozen_verdict(def, &summary, cd_skill, cox_int)
    } else {
        "not_shown"
    };
    let notes = format!(
        "artifact_sha256={} trained_through={} company_day_skill={:+.4} cox_int={} cox_slope={} evaluated={} extracted_resolved={} logged_in_time={} logged_late={} log_coverage={} chain_head={}",
        artifact.payload_sha256,
        artifact.trained_through,
        cd_skill,
        cox_int.map_or_else(|| "nan".into(), |v| format!("{v:+.3}")),
        cox_slope.map_or_else(|| "nan".into(), |v| format!("{v:.3}")),
        y.len(),
        extracted.len(),
        in_time.len(),
        sum.late,
        if coverage_ok { "ok" } else { "failed" },
        sum.head,
    );
    let run_id = record_frozen_lockbox_run(
        client,
        &def.id(),
        &def.spec_sha256(),
        def.method,
        def.lockbox_start,
        def.lockbox_end,
        &ds.ledger_date,
        verdict,
        false,
        &summary,
        &notes,
    )
    .map_err(|e| e.to_string())?;

    let dir = o.out_root.join(format!("{}.v{}", def.name, def.version));
    fs::create_dir_all(&dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    let mut md = render_lockbox_md(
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
    let _ = writeln!(
        md,
        "- Log: `{}` evaluated of `{}` resolved cases and `{}` logged in time (`{}` late); log coverage `{}`; chain head `{}`",
        y.len(),
        extracted.len(),
        in_time.len(),
        sum.late,
        if coverage_ok { "ok" } else { "failed (verdict not_shown)" },
        sum.head
    );
    fs::write(dir.join("scorecard.md"), &md)
        .map_err(|e| format!("could not write scorecard.md: {e}"))?;
    println!(
        "{} (run #{run_id})  LOCKBOX OPENED  verdict={verdict}  n={}  LL_skill={:+.4} [{}, {}]  1/cd={:+.4}  ECE={:.4}  Cox_int={}  log coverage {}",
        def.id(),
        summary.n,
        summary.ll_skill,
        summary.skill_ci_low.map_or_else(|| "—".into(), |v| format!("{v:+.4}")),
        summary.skill_ci_high.map_or_else(|| "—".into(), |v| format!("{v:+.4}")),
        cd_skill,
        summary.ece,
        cox_int.map_or_else(|| "—".into(), |v| format!("{v:+.3}")),
        if coverage_ok { "ok" } else { "FAILED" },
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
    reg: &FreezeRegistration,
    ledger_date: &str,
    ready_date: &str,
    opened_by: Option<&str>,
    log: &LogSummary,
    resolved: usize,
    issuers: usize,
    live_note: &str,
) -> String {
    let mut s = String::new();
    let _ = writeln!(
        s,
        "# Forward Scorecard Status: `{}`
",
        def.id()
    );
    let _ = writeln!(
        s,
        "**Method:** `{}` · **Artifact schema:** `{}` · **Artifact SHA-256:** `{}` · **Spec SHA-256:** `{}`",
        def.method, art.schema, art.payload_sha256, def.spec_sha256()
    );
    let _ = writeln!(
        s,
        "**Registered:** `{}` · **Trained through:** `{}` (train rows: `{}`, positives: `{}`, K-fold members: `{}`)",
        reg.frozen_on,
        art.trained_through,
        art.train_rows,
        art.train_positives,
        art.full_arm.members.len()
    );
    let _ = writeln!(
        s,
        "**Forward window:** `{}..{}` · **Opens when the ledger reaches:** `{}` (horizon {} + completeness lag {} days) · **Ledger date:** `{}`",
        def.lockbox_start, def.lockbox_end, ready_date, def.horizon_days, def.completeness_lag_days, ledger_date
    );
    let _ = writeln!(
        s,
        "**Lockbox state:** {}",
        opened_by.map_or_else(
            || "CLOSED (no label read)".into(),
            |by| format!("OPENED by `{by}`")
        )
    );
    let _ = writeln!(
        s,
        "
## Prediction log
"
    );
    let _ = writeln!(
        s,
        "- Logged predictions: `{}` across `{issuers}` issuers; logged within {} days of `known_on`: `{}`; late: `{}`",
        log.logged, def.log_deadline_days, log.in_time, log.late
    );
    let _ = writeln!(s, "- Chain head: `{}`", log.head);
    let _ = writeln!(
        s,
        "- Window cases whose label would count (`known_on + {}d <= {ledger_date}`): `{resolved}` (labels not read)",
        def.horizon_days + def.completeness_lag_days
    );
    let _ = writeln!(
        s,
        "
## Live Decay Monitoring

{live_note}
"
    );
    s
}

/// The same readiness facts as `status.md`, for the web app's Research page:
/// counts and dates only, never a label, a score or a skill figure.
#[allow(clippy::too_many_arguments)]
fn render_status_json(
    def: &FrozenModelDef,
    art: &TreeArtifact,
    ledger_date: &str,
    ready_date: &str,
    opened_by: Option<&str>,
    log: &[StoredPrediction],
    sum: &LogSummary,
    issuers: usize,
) -> String {
    use oe_alerts::render::json_string;
    let resolve_days = def.horizon_days + def.completeness_lag_days;
    let mut by_month: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for s in log {
        let e = by_month.entry(s.row.month.as_str()).or_default();
        e.0 += 1;
        if add_days_ymd(&s.row.known_on, resolve_days).as_str() <= ledger_date {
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
        "{{\"schema\":\"oe.forward_status.v1\",\"model_id\":{},\"method\":{},\"spec_sha256\":{},\"artifact_sha256\":{},\"trained_through\":{},\"train_rows\":{},\"train_positives\":{},\"horizon_days\":{},\"completeness_lag_days\":{},\"log_deadline_days\":{},\"lockbox_start\":{},\"lockbox_end\":{},\"ready_after\":{},\"ledger_date\":{},\"opened\":{},\"cases\":{},\"logged_in_time\":{},\"logged_late\":{},\"chain_head\":{},\"issuers\":{issuers},\"resolved\":{resolved},\"pending\":{},\"by_month\":[{}]}}
",
        json_string(&def.id()),
        json_string(def.method),
        json_string(&def.spec_sha256()),
        json_string(&art.payload_sha256),
        json_string(&art.trained_through),
        art.train_rows,
        art.train_positives,
        def.horizon_days,
        def.completeness_lag_days,
        def.log_deadline_days,
        json_string(def.lockbox_start),
        json_string(def.lockbox_end),
        json_string(ready_date),
        json_string(ledger_date),
        opened_by.is_some(),
        sum.logged,
        sum.in_time,
        sum.late,
        json_string(&sum.head),
        sum.logged - resolved,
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
        let def = FROZEN_MODELS.iter().find(|m| m.retired.is_none()).unwrap();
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
