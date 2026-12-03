//! `oe registry-build` and `oe investor <id or key>`: the investor registry
//! (Phase 2, ADR 0013). Run `oe people-index` first; the registry is built
//! over its candidates.

use std::path::Path;

pub const CORRECTIONS: &str = "registry/corrections.tsv";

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
    let mut it = argv.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--corrections" => {
                file = it.next().ok_or("--corrections needs a file")?.clone();
            }
            other => return Err(format!("unexpected argument {other:?}")),
        }
    }
    let corrections = load_correction_lines(&file)?;
    let mut client = connect()?;
    let started = std::time::Instant::now();
    let r = oe_store::build_registry(&mut client, &corrections).map_err(|e| e.to_string())?;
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
