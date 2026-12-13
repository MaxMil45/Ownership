//! `oe model-export --sequences <round2 folder>`: write the filing sequences of
//! `research.sequence_transformer@1` for exactly the cases of the Round 2 exports
//! (`research/specs/sequence_transformer.v1.md`).
//!
//! Cases are read from `next_buyer.r2/data.csv` and `sale_follows_notice.r2/data.csv`,
//! never rebuilt. No case on or after the target's lockbox start is read. Output per
//! target: `tokens.bin` (fixed-width records), `cases.csv` (the same order) and
//! `meta.json`. Integers only: no names, no text.

use oe_alerts::render::json_string;
use oe_store::model_sequences::{
    build_sequences, encode, SeqCase, SeqTarget, EIGHT_K_ITEMS, MAX_AGE_DAYS, MAX_TOKENS,
    RECORD_BYTES,
};
use std::fs;
use std::path::Path;

const TARGETS: [(&str, SeqTarget, &str); 2] = [
    ("next_buyer", SeqTarget::NextBuyer, "2025-01-01"),
    (
        "sale_follows_notice",
        SeqTarget::SaleFollowsNotice,
        "2026-01-01",
    ),
];

/// The first three fields (`case_ref,issuer_cik,known_on`) of a Round 2 data row.
fn first_fields(line: &str) -> Result<(String, i64, String), String> {
    let mut f = line.splitn(4, ',');
    let (Some(a), Some(b), Some(c)) = (f.next(), f.next(), f.next()) else {
        return Err(format!("short row {line:?}"));
    };
    if a.contains('"') || b.contains('"') || c.contains('"') {
        return Err(format!("quoted field in row {line:?}"));
    }
    let cik = b
        .parse::<i64>()
        .map_err(|e| format!("issuer_cik {b:?}: {e}"))?;
    Ok((a.to_string(), cik, c.to_string()))
}

fn read_cases(path: &Path, lockbox: &str) -> Result<Vec<SeqCase>, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut lines = text.lines();
    let header = lines.next().unwrap_or_default();
    if !header.starts_with("case_ref,issuer_cik,known_on,") {
        return Err(format!("{}: unexpected header", path.display()));
    }
    let mut cases = Vec::new();
    for line in lines.filter(|l| !l.is_empty()) {
        let (case_ref, issuer_cik, known_on) = first_fields(line)?;
        if known_on.as_str() >= lockbox {
            return Err(format!(
                "{}: case {case_ref} is on or after the lockbox start {lockbox}",
                path.display()
            ));
        }
        cases.push(SeqCase {
            case_ref,
            issuer_cik,
            known_on,
        });
    }
    Ok(cases)
}

pub fn export_sequences(round2_dir: &Path, out_root: &Path) -> Result<(), String> {
    let url = crate::dbcmd::database_url()?;
    let mut client = oe_store::connect(&url).map_err(|e| e.to_string())?;
    for (name, target, lockbox) in TARGETS {
        let started = std::time::Instant::now();
        let src = round2_dir.join(format!("{name}.r2"));
        let cases = read_cases(&src.join("data.csv"), lockbox)?;
        let sequences = build_sequences(&mut client, target, &cases).map_err(|e| e.to_string())?;
        let dir = out_root.join(format!("{name}.seq"));
        fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        fs::write(dir.join("tokens.bin"), encode(&sequences))
            .map_err(|e| format!("tokens.bin: {e}"))?;
        let mut csv = String::from("case_ref,known_on,tokens\n");
        for (c, s) in cases.iter().zip(&sequences) {
            csv.push_str(&format!("{},{},{}\n", c.case_ref, c.known_on, s.len()));
        }
        fs::write(dir.join("cases.csv"), csv).map_err(|e| format!("cases.csv: {e}"))?;
        let max_known = cases
            .iter()
            .map(|c| c.known_on.as_str())
            .max()
            .unwrap_or("");
        let source_meta = fs::read_to_string(src.join("meta.json")).unwrap_or_default();
        let ledger_date = source_meta
            .split("\"ledger_date\":")
            .nth(1)
            .and_then(|r| r.split('"').nth(1))
            .unwrap_or("");
        let kinds: &[u8] = if target == SeqTarget::SaleFollowsNotice {
            &[1, 2, 3, 4, 5, 6, 7, 8]
        } else {
            &[1, 2, 3, 4, 5, 6]
        };
        let meta = format!(
            "{{\n\"schema\":\"sequence.v1\",\n\"study\":{},\n\"target\":{},\n\"source_export\":{},\n\"ledger_date\":{},\n\"rows\":{},\n\"max_tokens\":{},\n\"record_bytes\":{},\n\"max_age_days\":{},\n\"kinds\":[{}],\n\"eight_k_items\":[{}],\n\"lockbox_start\":{},\n\"max_known_on\":{},\n\"track\":1,\n\"survivors_only\":false,\n\"price_derived\":false\n}}\n",
            json_string("research.sequence_transformer@1"),
            json_string(name),
            json_string(&format!("{name}.r2")),
            json_string(ledger_date),
            cases.len(),
            MAX_TOKENS,
            RECORD_BYTES,
            MAX_AGE_DAYS,
            kinds.iter().map(u8::to_string).collect::<Vec<_>>().join(","),
            EIGHT_K_ITEMS.iter().map(|i| json_string(i)).collect::<Vec<_>>().join(","),
            json_string(lockbox),
            json_string(max_known),
        );
        fs::write(dir.join("meta.json"), meta).map_err(|e| format!("meta.json: {e}"))?;
        let tokens: usize = sequences.iter().map(Vec::len).sum();
        let empty = sequences.iter().filter(|s| s.is_empty()).count();
        println!(
            "seq {name}: {} cases, {tokens} tokens ({:.1} per case, {empty} empty), {:.1} s -> {}",
            cases.len(),
            tokens as f64 / cases.len().max(1) as f64,
            started.elapsed().as_secs_f64(),
            dir.display()
        );
    }
    Ok(())
}
