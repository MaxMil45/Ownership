//! `oe <step> ... --if-changed`: run a rebuild step only when something it
//! depends on changed since its last successful run.
//!
//! A step's fingerprint covers the program (size and time of `oe` itself),
//! the arguments, the files the step reads (`Step::files`), and the
//! signature of every database table (see `oe_store::stamp`) except the
//! tables that steps LATER in [`PIPELINE`] write: those are its outputs'
//! consumers, not its inputs. After a successful run the fingerprint is
//! stored; the next `--if-changed` run compares and skips when equal.
//!
//! A table a step writes but does not declare in `Step::writes` is only a
//! lost skip, never a wrong one: it counts as an input of the steps before
//! it, which then run again. Such tables are printed after the run.

use oe_store::stamp;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::{Duration, Instant, UNIX_EPOCH};

pub const FLAG: &str = "--if-changed";

pub struct Step {
    pub cmd: &'static str,
    /// Files or folders the step reads besides the database.
    pub files: &'static [&'static str],
    /// Tables the step writes (rebuilds or appends to).
    pub writes: &'static [&'static str],
}

/// The rebuild steps in the order `scripts/update.ps1` runs them, with the
/// steps between them whose writes later steps must not count as inputs.
pub const PIPELINE: &[Step] = &[
    Step {
        cmd: "ptr-load",
        files: &["data/officials/house"],
        writes: &["house_transaction", "house_report_read"],
    },
    Step {
        cmd: "shares-outstanding",
        files: &["data/sec/frames"],
        writes: &[
            "shares_outstanding_fact",
            "shares_outstanding_load",
            "issuer_shares",
        ],
    },
    Step {
        cmd: "sic-codes",
        files: &["data/sec/submissions"],
        writes: &["issuer_sic"],
    },
    Step {
        cmd: "aliases",
        files: &["data/sec/submissions"],
        writes: &["issuer_alias"],
    },
    Step {
        cmd: "company-directory",
        files: &[],
        writes: &["issuer_directory"],
    },
    Step {
        cmd: "people-index",
        files: &["registry/corrections.tsv"],
        writes: &["people_candidate", "people_token", "people_name"],
    },
    Step {
        cmd: "registry-build",
        files: &["registry/corrections.tsv"],
        writes: &[
            "investor",
            "identity",
            "investor_link",
            "investor_alias",
            "investor_redirect",
            "review_item",
            "registry_build",
            "registry_correction",
            "investor_relationship",
        ],
    },
    Step {
        cmd: "events-build",
        files: &["data/periodic"],
        writes: &["event_feed", "f13_event_period", "f13_event_cache"],
    },
    Step {
        cmd: "outcomes-build",
        files: &[],
        writes: &[
            "outcome",
            "outcome_build",
            "issuer_price_series",
            "price_adjustment",
        ],
    },
    Step {
        cmd: "model-scorecard",
        files: &["models/frozen", "data/models/frozen"],
        writes: &["forward_prediction"],
    },
    Step {
        cmd: "lab signals",
        files: &[],
        writes: &["lab_signal", "lab_pool", "lab_signal_build"],
    },
    Step {
        cmd: "lab paper",
        files: &[],
        writes: &[
            "lab_strategy",
            "lab_run",
            "lab_frozen",
            "lab_paper",
            "lab_paper_mark",
        ],
    },
    // Network steps that never use `--if-changed`, listed so their tables do
    // not count as inputs of the steps before them.
    Step {
        cmd: "lda-reports",
        files: &[],
        writes: &["lda_report", "lda_activity", "lda_sweep", "lda_client_link"],
    },
    Step {
        cmd: "federal-contracts",
        files: &[],
        writes: &[
            "contract_recipient",
            "contract_year",
            "contract_agency",
            "contract_run",
        ],
    },
    Step {
        cmd: "npx",
        files: &[],
        writes: &[
            "npx_filing",
            "npx_series",
            "npx_matter",
            "npx_vote",
            "npx_pending",
            "npx_matter_total",
            "npx_meeting",
            "npx_filer_meeting",
        ],
    },
    Step {
        cmd: "db-maintain",
        files: &[],
        writes: &[],
    },
];

fn position(args: &[String]) -> Option<usize> {
    if args.len() >= 2 {
        let two = format!("{} {}", args[0], args[1]);
        if let Some(i) = PIPELINE.iter().position(|s| s.cmd == two) {
            return Some(i);
        }
    }
    let one = args.first().map(String::as_str).unwrap_or("");
    PIPELINE.iter().position(|s| s.cmd == one)
}

/// Tables that do not count as inputs of the step at `index`: what later
/// steps write (unless this step or an earlier one writes it too).
fn excluded(index: usize) -> BTreeSet<&'static str> {
    let upstream: BTreeSet<&str> = PIPELINE[..=index]
        .iter()
        .flat_map(|s| s.writes.iter().copied())
        .collect();
    let mut out: BTreeSet<&str> = PIPELINE[index + 1..]
        .iter()
        .flat_map(|s| s.writes.iter().copied())
        .filter(|t| !upstream.contains(t))
        .collect();
    out.insert("step_stamp");
    out
}

/// `size:modified` of a file, or for a folder the number of files, their
/// total size, and a hash of every (path, size, modified time).
fn file_signature(path: &Path) -> String {
    fn stamp_of(m: &std::fs::Metadata) -> (u64, u128) {
        let t = m
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        (m.len(), t)
    }
    fn walk(dir: &Path, out: &mut Vec<(String, u64, u128)>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            let p = e.path();
            let Ok(m) = e.metadata() else { continue };
            if m.is_dir() {
                walk(&p, out);
            } else {
                let (len, t) = stamp_of(&m);
                out.push((p.to_string_lossy().into_owned(), len, t));
            }
        }
    }
    match std::fs::metadata(path) {
        Err(_) => "missing".into(),
        Ok(m) if m.is_file() => {
            let (len, t) = stamp_of(&m);
            format!("{len}:{t}")
        }
        Ok(_) => {
            let mut files = Vec::new();
            walk(path, &mut files);
            files.sort();
            let total: u64 = files.iter().map(|f| f.1).sum();
            let mut text = String::new();
            for (p, len, t) in &files {
                text.push_str(&format!("{p}\t{len}\t{t}\n"));
            }
            format!(
                "{} files, {total} bytes, {}",
                files.len(),
                &oe_core::sha256_hex(text.as_bytes())[..16]
            )
        }
    }
}

fn program_signature() -> String {
    std::env::current_exe()
        .ok()
        .map_or_else(|| "unknown".into(), |p| file_signature(&p))
}

/// Every input of the step, one `key\tvalue` line each, sorted.
fn fingerprint(
    client: &mut oe_store::Client,
    index: usize,
    args: &[String],
    tables: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, String> {
    let step = &PIPELINE[index];
    let skip = excluded(index);
    let mut fp = BTreeMap::new();
    fp.insert("program".to_string(), program_signature());
    fp.insert("args".to_string(), args.join(" "));
    fp.insert(
        "stats_reset".to_string(),
        stamp::database_signature(client).map_err(|e| e.to_string())?,
    );
    for f in step.files {
        fp.insert(format!("file:{f}"), file_signature(Path::new(f)));
    }
    for (t, sig) in tables {
        if !skip.contains(t.as_str()) {
            fp.insert(format!("table:{t}"), sig.clone());
        }
    }
    Ok(fp)
}

fn encode(fp: &BTreeMap<String, String>) -> String {
    fp.iter().map(|(k, v)| format!("{k}\t{v}\n")).collect()
}

fn decode(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|l| l.split_once('\t'))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

/// Keys whose value differs (or that exist on one side only).
fn changed_keys(old: &BTreeMap<String, String>, new: &BTreeMap<String, String>) -> Vec<String> {
    let keys: BTreeSet<&String> = old.keys().chain(new.keys()).collect();
    keys.into_iter()
        .filter(|k| old.get(*k) != new.get(*k))
        .cloned()
        .collect()
}

fn connect() -> Result<oe_store::Client, String> {
    let url = std::env::var("DATABASE_URL")
        .map_err(|_| "--if-changed needs DATABASE_URL (see `oe db-status`)".to_string())?;
    oe_store::connect(&url).map_err(|e| e.to_string())
}

/// Runs `run(args)` unless the step's inputs are unchanged since its last
/// successful `--if-changed` run.
pub fn if_changed(args: &[String], run: fn(&[String]) -> Result<(), String>) -> Result<(), String> {
    let Some(index) = position(args) else {
        let known: Vec<&str> = PIPELINE.iter().map(|s| s.cmd).collect();
        return Err(format!(
            "{FLAG} works with these steps only: {}",
            known.join(", ")
        ));
    };
    let cmd = PIPELINE[index].cmd;
    let key = args.join(" ");
    let mut client = connect()?;
    oe_store::check_schema(&mut client).map_err(|e| e.to_string())?;
    let before = stamp::table_signatures(&mut client).map_err(|e| e.to_string())?;
    let now = fingerprint(&mut client, index, args, &before)?;
    let stored = stamp::get_stamp(&mut client, &key).map_err(|e| e.to_string())?;
    if let Some((text, when)) = &stored {
        let old = decode(text);
        if old == now {
            println!("{cmd}: nothing it reads changed since its run at {when}; skipped");
            return Ok(());
        }
        let changed = changed_keys(&old, &now);
        let shown: Vec<&str> = changed.iter().take(6).map(String::as_str).collect();
        let more = changed.len().saturating_sub(shown.len());
        println!(
            "{cmd}: running, changed since {when}: {}{}",
            shown.join(", "),
            if more > 0 {
                format!(" and {more} more")
            } else {
                String::new()
            }
        );
    } else {
        println!("{cmd}: running (no earlier run recorded)");
    }
    drop(client);

    let started = Instant::now();
    run(args)?;
    let seconds = started.elapsed().as_secs_f64();

    let mut client = connect()?;
    let after = stamp::settled_signatures(&mut client, Duration::from_secs(10))
        .map_err(|e| e.to_string())?;
    let step = &PIPELINE[index];
    let undeclared: Vec<&String> = after
        .iter()
        .filter(|(t, sig)| {
            before.get(*t) != Some(*sig)
                && !step.writes.contains(&t.as_str())
                && t.as_str() != "step_stamp"
        })
        .map(|(t, _)| t)
        .collect();
    if !undeclared.is_empty() {
        let names: Vec<&str> = undeclared.iter().map(|s| s.as_str()).collect();
        eprintln!(
            "note: {cmd} also wrote {} (not listed in stepgate::PIPELINE; earlier steps will run again next time)",
            names.join(", ")
        );
    }
    let done = fingerprint(&mut client, index, args, &after)?;
    stamp::put_stamp(&mut client, &key, &encode(&done), seconds).map_err(|e| e.to_string())?;
    Ok(())
}

/// `oe step-stamps [--clear]`: when each rebuild step last ran (and how
/// long it took), or forget them all so every step runs again.
pub fn step_stamps(argv: &[String]) -> Result<(), String> {
    let clear = match argv {
        [] => false,
        [a] if a == "--clear" => true,
        [a, ..] => return Err(format!("unexpected argument {a:?}")),
    };
    let mut client = connect()?;
    oe_store::check_schema(&mut client).map_err(|e| e.to_string())?;
    if clear {
        let n = stamp::clear_stamps(&mut client).map_err(|e| e.to_string())?;
        println!("{n} stamp(s) removed: every step runs on its next --if-changed run");
        return Ok(());
    }
    let rows = stamp::list_stamps(&mut client).map_err(|e| e.to_string())?;
    if rows.is_empty() {
        println!("no step has run with {FLAG} yet");
    }
    for (step, when, seconds) in rows {
        println!("{when}  {seconds:>7.1} s  {step}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_ignores_what_later_steps_write_but_not_its_own_inputs() {
        let i = position(&["people-index".to_string()]).unwrap();
        let ex = excluded(i);
        assert!(ex.contains("event_feed"), "written later");
        assert!(ex.contains("investor"), "written later");
        assert!(ex.contains("lab_signal"), "written later");
        assert!(ex.contains("lab_paper"), "written later");
        assert!(
            !ex.contains("issuer_directory"),
            "written earlier: an input"
        );
        assert!(!ex.contains("people_token"), "its own output stays in");
        assert!(ex.contains("step_stamp"));
        let lab_sig = position(&["lab".to_string(), "signals".to_string()]).unwrap();
        let lab_ex = excluded(lab_sig);
        assert!(
            lab_ex.contains("lab_paper"),
            "lab paper is downstream of lab signals"
        );
        assert!(
            lab_ex.contains("lab_run"),
            "lab backtests do not invalidate lab signals"
        );
        assert!(
            !lab_ex.contains("lab_signal"),
            "lab signals owns lab_signal"
        );
        let last = PIPELINE.len() - 1;
        assert_eq!(excluded(last), BTreeSet::from(["step_stamp"]));
    }

    #[test]
    fn changed_keys_lists_both_sides() {
        let a = decode("table:a\t1\ntable:b\t2\n");
        let b = decode("table:a\t1\ntable:b\t3\ntable:c\t1\n");
        assert_eq!(changed_keys(&a, &b), vec!["table:b", "table:c"]);
        assert_eq!(decode(&encode(&b)), b);
    }

    #[test]
    fn a_folder_signature_changes_when_a_file_changes() {
        let dir = std::env::temp_dir().join(format!("oe-stepgate-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub/a.txt"), "one").unwrap();
        let first = file_signature(&dir);
        assert_eq!(first, file_signature(&dir), "stable");
        std::fs::write(dir.join("b.txt"), "two").unwrap();
        let second = file_signature(&dir);
        assert_ne!(first, second);
        assert!(second.starts_with("2 files, 6 bytes"), "{second}");
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(file_signature(&dir), "missing");
    }
}
