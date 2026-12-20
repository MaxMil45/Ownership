//! `oe registry-build` and `oe investor <id or key>`: the investor registry
//! (Phase 2, ADR 0013). Run `oe people-index` first; the registry is built
//! over its candidates.

use std::collections::HashSet;
use std::path::Path;

pub const CORRECTIONS: &str = "registry/corrections.tsv";
pub const GOLD: &str = "registry/gold.tsv";
pub const DEFAULT_WORKSHEET: &str = "data/review/gold-worksheet.tsv";

fn connect() -> Result<oe_store::Client, String> {
    let url = std::env::var("DATABASE_URL")
        .map_err(|_| "DATABASE_URL is not set (see `oe db-status`)".to_string())?;
    oe_store::connect(&url).map_err(|e| e.to_string())
}

/// The reviewed correction lines, or none when the file does not exist.
pub fn load_correction_lines(file: &str) -> Result<Vec<oe_store::CorrectionLine>, String> {
    if !Path::new(file).exists() {
        return Ok(Vec::new());
    }
    let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
    oe_store::parse_correction_lines(&text)
}

/// The reviewed corrections, or none when the file does not exist.
pub fn load_corrections(file: &str) -> Result<Vec<oe_store::Correction>, String> {
    load_correction_lines(file).map(|v| v.into_iter().map(|l| l.correction).collect())
}

pub fn registry_build(argv: &[String]) -> Result<(), String> {
    let mut file = CORRECTIONS.to_string();
    let mut allow_jump = false;
    let mut it = argv.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--corrections" => {
                file = it.next().ok_or("--corrections needs a file")?.clone();
            }
            "--allow-jump" => allow_jump = true,
            other => return Err(format!("unexpected argument {other:?}")),
        }
    }
    let corrections = load_correction_lines(&file)?;
    let mut client = connect()?;
    let started = std::time::Instant::now();
    // Fails before TRUNCATE if automatic rule counts jumped sharply unless
    // --allow-jump is passed; returns before build_relationships so the old
    // registry and relationships stay intact.
    let r = oe_store::build_registry_checked(&mut client, &corrections, allow_jump)
        .map_err(|e| e.to_string())?;
    for d in &r.drift {
        eprintln!("  allowed jump: {}", d.describe());
    }
    println!(
        "registry rebuilt in {:.0} s: {} investors, {} identities, {} links, {} aliases, {} for review ({} official-to-insider), {} corrections applied",
        started.elapsed().as_secs_f64(),
        r.investors,
        r.identities,
        r.links,
        r.aliases,
        r.review_items,
        r.official_suggestions,
        r.corrections
    );
    let m = &r.mentions;
    println!(
        "Form 144 / Item 408 names tied to insiders: {} by the filer's SEC number, {} Form 144 and {} Item 408 by name; {} ambiguous + {} similar-name for review, {} not matched",
        m.f144_by_filer_cik, m.f144_by_name, m.i408_by_name, m.for_review, m.near_for_review, m.unmatched
    );
    println!(
        "Form D related persons tied to insiders of the same company: {} by exact name; {} matched no owner (companies with Forms 3/4/5 only)",
        m.form_d_by_name, m.form_d_unmatched
    );
    let rel = oe_store::build_relationships(&mut client).map_err(|e| e.to_string())?;
    println!(
        "relationships: {} ({} joint filers, {} group members, {} co-reporters, {} 13F fund-family pairs); {} filings with too many names left out, {} 13D/G persons and {} 13F other managers without an identity",
        rel.relationships,
        rel.joint_filer,
        rel.group_member,
        rel.co_reporter,
        rel.reports_for,
        rel.too_large,
        rel.unresolved_persons,
        rel.unresolved_managers
    );
    for line in &r.summary {
        println!("  {line}");
    }
    for c in &r.corrections_unmatched {
        eprintln!("  correction not applied (an identity is not in the registry): {c}");
    }
    Ok(())
}

pub fn investor(argv: &[String]) -> Result<(), String> {
    let key = argv.join(" ");
    if key.trim().is_empty() {
        return Err(
            "usage: oe investor <inv:cik:123 | cik:123 | bioguide:X000000 | holder:...>".into(),
        );
    }
    let mut client = connect()?;
    let Some(v) = oe_store::investor_view(&mut client, key.trim()).map_err(|e| e.to_string())?
    else {
        println!("no investor for {key:?} (run `oe registry-build`)");
        return Ok(());
    };
    if let Some(old) = &v.redirected_from {
        println!("{old} is now {}", v.investor_id);
    }
    println!(
        "{} ({}, {} by {}): {} filings {} .. {}",
        v.display_name,
        v.kind,
        v.investor_id,
        v.kind_by,
        v.filings,
        v.first_on.as_deref().unwrap_or("?"),
        v.last_on.as_deref().unwrap_or("?")
    );
    for l in &v.links {
        let proof = l
            .evidence_accession
            .as_deref()
            .or(l.evidence_url.as_deref())
            .unwrap_or("");
        println!(
            "  [{}] {} {}: {} {}",
            l.tier, l.rule_id, l.identity_key, l.note, proof
        );
    }
    for rel in &v.relationships {
        let kind = match (rel.kind.as_str(), rel.other_is_parent) {
            ("reports_for", Some(true)) => "13F: reported by",
            ("reports_for", Some(false)) => "13F: reports for",
            (k, _) => k,
        };
        println!(
            "  {} {} ({}; {} filing(s) {}..{}, latest {})",
            kind,
            rel.other_name,
            rel.other_id,
            rel.filings,
            rel.first_on.as_deref().unwrap_or("?"),
            rel.last_on.as_deref().unwrap_or("?"),
            rel.evidence_accession
        );
    }
    for (name, source, from, to) in &v.aliases {
        println!(
            "  name {name} ({source}{})",
            match (from, to) {
                (Some(f), Some(t)) => format!(" {f}..{t}"),
                (None, Some(t)) => format!(" until {t}"),
                _ => String::new(),
            }
        );
    }
    Ok(())
}

fn clean_tsv(s: &str) -> String {
    s.replace(['\t', '\r', '\n'], " ").trim().to_string()
}

/// `oe registry-sample [--per-rule 30] [--seed 2026] [--out data/review/gold-worksheet.tsv]
///  [--gold registry/gold.tsv] [--corrections registry/corrections.tsv]`
pub fn registry_sample(argv: &[String]) -> Result<(), String> {
    let mut per_rule: i64 = 30;
    let mut seed = "2026".to_string();
    let mut out_path = DEFAULT_WORKSHEET.to_string();
    let mut gold_path = GOLD.to_string();
    let mut corr_path = CORRECTIONS.to_string();
    let mut it = argv.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--per-rule" => {
                let v = it.next().ok_or("--per-rule needs a number")?;
                per_rule = v
                    .parse::<i64>()
                    .map_err(|_| format!("--per-rule must be a positive number (got {v:?})"))?;
                if per_rule < 1 {
                    return Err("--per-rule must be at least 1".into());
                }
            }
            "--seed" => seed = it.next().ok_or("--seed needs a value")?.clone(),
            "--out" => out_path = it.next().ok_or("--out needs a path")?.clone(),
            "--gold" => gold_path = it.next().ok_or("--gold needs a path")?.clone(),
            "--corrections" => corr_path = it.next().ok_or("--corrections needs a path")?.clone(),
            other => return Err(format!("unexpected argument {other:?}")),
        }
    }
    let mut exclude: HashSet<(String, String)> = HashSet::new();
    for c in load_corrections(&corr_path)? {
        let (a, b) = c.identities();
        exclude.insert(oe_store::pair_key(a, b));
    }
    if Path::new(&gold_path).exists() {
        let text = std::fs::read_to_string(&gold_path).map_err(|e| format!("{gold_path}: {e}"))?;
        for g in oe_store::parse_gold(&text)? {
            exclude.insert(oe_store::pair_key(&g.identity_a, &g.identity_b));
        }
    }
    let mut client = connect()?;
    let rows = oe_store::draw_gold_sample(&mut client, per_rule, &seed, &exclude)
        .map_err(|e| e.to_string())?;
    let out = Path::new(&out_path);
    if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    // First six columns match `registry/gold.tsv` exactly so verified rows
    // (columns 1–6) can be copied straight in without reordering; helper
    // columns 7–10 stay local in the worksheet.
    let mut buf = String::from(
        "identity_a\tidentity_b\tverdict\trule_hint\tproof\tnote\tstratum\tname_a\tname_b\tevidence_url\n",
    );
    for r in &rows {
        buf.push_str(&format!(
            "{}\t{}\t\t{}\t\t\t{}\t{}\t{}\t{}\n",
            clean_tsv(&r.identity_a),
            clean_tsv(&r.identity_b),
            clean_tsv(&r.rule_id),
            clean_tsv(&r.stratum),
            clean_tsv(&r.name_a),
            clean_tsv(&r.name_b),
            clean_tsv(&r.evidence_url),
        ));
    }
    std::fs::write(out, buf).map_err(|e| format!("{out_path}: {e}"))?;
    let mut by_stratum: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
    for r in &rows {
        *by_stratum.entry(r.stratum.as_str()).or_default() += 1;
    }
    println!(
        "wrote {} pairs to {out_path} (seed {seed:?}, excluded {} already in gold/corrections):",
        rows.len(),
        exclude.len()
    );
    for (s, n) in by_stratum {
        println!("  {s}: {n}");
    }
    println!(
        "Fill verdict/proof/note in the first 6 columns, copy columns 1-6 of verified rows into {gold_path} (keeping names out of git), and run `oe registry-score`."
    );
    Ok(())
}

/// `oe registry-score [--gold registry/gold.tsv] [--corrections registry/corrections.tsv] [--strict]`
pub fn registry_score(argv: &[String]) -> Result<(), String> {
    let mut gold_path = GOLD.to_string();
    let mut corr_path = CORRECTIONS.to_string();
    let mut strict = false;
    let mut it = argv.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--gold" => gold_path = it.next().ok_or("--gold needs a path")?.clone(),
            "--corrections" => corr_path = it.next().ok_or("--corrections needs a path")?.clone(),
            "--strict" => strict = true,
            other => return Err(format!("unexpected argument {other:?}")),
        }
    }
    let text = std::fs::read_to_string(&gold_path).map_err(|e| format!("{gold_path}: {e}"))?;
    let entries = oe_store::parse_gold(&text)?;
    let corrections = load_corrections(&corr_path)?;
    if entries.is_empty() {
        println!(
            "{gold_path} has no verdicts yet. Draw a worksheet with `oe registry-sample`, check each pair against SEC/House filings, and add verdicts to {gold_path}."
        );
        return Ok(());
    }
    let mut client = connect()?;
    let rep =
        oe_store::score_gold_db(&mut client, &entries, &corrections).map_err(|e| e.to_string())?;
    println!(
        "gold sample ({gold_path}): {} pairs ({} same, {} different, {} unsure; {} missing from DB, {} also in corrections.tsv)",
        rep.total, rep.same, rep.different, rep.unsure, rep.missing, rep.in_corrections
    );
    if !rep.by_rule.is_empty() {
        println!("\nLinked pairs by rule and tier:");
        for r in &rep.by_rule {
            let decided = r.true_pos + r.false_pos;
            let pct = if decided > 0 {
                format!("{:.1}%", 100.0 * r.true_pos as f64 / decided as f64)
            } else {
                "n/a".into()
            };
            println!(
                "  [tier {}] {}: {}/{} right ({pct}; {} wrong, {} unsure)",
                r.tier, r.rule_id, r.true_pos, decided, r.false_pos, r.unsure
            );
        }
    }
    if !rep.tier_c.is_empty() {
        println!("\nTier-C suggestions (acceptance rate):");
        for s in &rep.tier_c {
            let decided = s.accepted + s.rejected;
            let pct = if decided > 0 {
                format!("{:.1}%", 100.0 * s.accepted as f64 / decided as f64)
            } else {
                "n/a".into()
            };
            println!(
                "  {}: {}/{} accepted ({pct}; {} rejected, {} unsure)",
                s.rule_id, s.accepted, decided, s.rejected, s.unsure
            );
        }
    }
    println!(
        "\nRecall over {} present `same` pair(s):",
        rep.same_evaluated
    );
    if let Some(r) = rep.recall_auto() {
        println!(
            "  automatic (tier A/B, excl. corrections): {}/{} ({:.1}%)",
            rep.same_auto_linked,
            rep.same_auto_evaluated,
            100.0 * r
        );
    }
    if let Some(r) = rep.recall_linked() {
        println!(
            "  all linked (tier A/B/R): {}/{} ({:.1}%)",
            rep.same_linked,
            rep.same_evaluated,
            100.0 * r
        );
    }
    if let Some(r) = rep.recall_with_review() {
        println!(
            "  linked or suggested at tier C: {}/{} ({:.1}%)",
            rep.same_linked + rep.same_suggested,
            rep.same_evaluated,
            100.0 * r
        );
    }
    if !rep.wrong_auto_links.is_empty() {
        println!(
            "\nWRONG automatic (tier A/B) links ({} — Gate 2 requires 0):",
            rep.wrong_auto_links.len()
        );
        for w in &rep.wrong_auto_links {
            println!(
                "  [tier {}] {} : {} <-> {} {}",
                w.tier, w.rule_id, w.identity_a, w.identity_b, w.note
            );
        }
        if strict {
            return Err(format!(
                "{} wrong automatic link(s) in the gold sample",
                rep.wrong_auto_links.len()
            ));
        }
    } else {
        println!("\nAutomatic (tier A/B) wrong links: 0 (meets Gate 2 target).");
    }
    Ok(())
}
