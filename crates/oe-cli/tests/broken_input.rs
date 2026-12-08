//! Parsers must answer broken input with an error or an empty result, never
//! a panic, a hang or a stack overflow (roadmap Phase 5, hardening).
//!
//! No fuzzing engine (ADR 0001: no new dependencies): every real and
//! synthetic fixture is damaged in fixed, seeded ways (cut off, bytes
//! changed, a piece removed or repeated, pieces swapped) and fed to the
//! parser. A panic fails the test and names the fixture and the mutation.
//! `OE_MUTATIONS=<n>` raises the number of mutations per fixture (default
//! 40) for a longer local run.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64*: fixed seed, so a failure repeats.
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() % n as u64) as usize
        }
    }
}

fn mutations() -> usize {
    std::env::var("OE_MUTATIONS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(40)
}

/// `count` damaged copies of `data`, each with a label.
fn damaged(data: &[u8], seed: u64, count: usize) -> Vec<(String, Vec<u8>)> {
    let mut rng = Rng(seed | 1);
    let mut out = vec![
        ("empty".to_string(), Vec::new()),
        (
            "one byte".to_string(),
            data.iter().take(1).copied().collect(),
        ),
    ];
    if data.is_empty() {
        return out;
    }
    for i in 0..count {
        let mut d = data.to_vec();
        let label = match i % 6 {
            0 => {
                let at = rng.below(d.len());
                d.truncate(at);
                format!("cut at {at}")
            }
            1 => {
                let n = 1 + rng.below(8);
                for _ in 0..n {
                    let at = rng.below(d.len());
                    d[at] = rng.next() as u8;
                }
                format!("{n} bytes changed")
            }
            2 => {
                let a = rng.below(d.len());
                let b = (a + 1 + rng.below(200)).min(d.len());
                d.drain(a..b);
                format!("removed {a}..{b}")
            }
            3 => {
                let a = rng.below(d.len());
                let b = (a + 1 + rng.below(200)).min(d.len());
                let piece = d[a..b].to_vec();
                let at = rng.below(d.len());
                d.splice(at..at, piece);
                format!("repeated {a}..{b} at {at}")
            }
            4 => {
                let a = rng.below(d.len());
                let b = rng.below(d.len());
                d.swap(a, b);
                let n = 1 + rng.below(20);
                for k in 0..n {
                    let x = rng.below(d.len());
                    let y = (x + k + 1).min(d.len() - 1);
                    d.swap(x, y);
                }
                format!("swapped around {a}/{b}")
            }
            _ => {
                // Markup characters where they hurt most.
                let marks = [
                    b'<', b'>', b'&', b'"', b'\'', b'/', b'=', 0, b'\n', b'%', b'{',
                ];
                let n = 1 + rng.below(6);
                for _ in 0..n {
                    let at = rng.below(d.len());
                    d[at] = marks[rng.below(marks.len())];
                }
                format!("{n} markup bytes")
            }
        };
        out.push((label, d));
    }
    out
}

fn files_in(dir: &str, ext: &str) -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(dir);
    let mut out = Vec::new();
    fn walk(p: &Path, ext: &str, out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(p) else { return };
        for e in rd.flatten() {
            let path = e.path();
            if path.is_dir() {
                walk(&path, ext, out);
            } else if path.extension().is_some_and(|x| x == ext) {
                out.push(path);
            }
        }
    }
    walk(&root, ext, &mut out);
    out.sort();
    out
}

/// Runs `parse` on the fixture and on its damaged copies.
fn survive(dir: &str, ext: &str, parse: impl Fn(&str)) {
    let files = files_in(dir, ext);
    assert!(!files.is_empty(), "no .{ext} fixtures in {dir}");
    let count = mutations();
    for (n, path) in files.iter().enumerate() {
        let bytes = std::fs::read(path).unwrap();
        for (label, d) in damaged(&bytes, 0x9E37_79B9 + n as u64, count) {
            let text = String::from_utf8_lossy(&d).into_owned();
            let r = catch_unwind(AssertUnwindSafe(|| parse(&text)));
            assert!(
                r.is_ok(),
                "{} panicked on a damaged copy ({label})",
                path.display()
            );
        }
    }
}

#[test]
fn form_3_4_5_parser_survives_damaged_filings() {
    survive("form4", "xml", |t| {
        let _ = oe_form4::parse(t);
    });
}

#[test]
fn form_144_parser_survives_damaged_filings() {
    survive("form144", "xml", |t| {
        let _ = oe_form144::parse(t);
    });
}

#[test]
fn schedule_13_parser_survives_damaged_filings() {
    survive("sched13", "xml", |t| {
        let _ = oe_sched13::parse(t);
    });
}

#[test]
fn item_408_reader_survives_damaged_reports() {
    survive("item408", "htm", |t| {
        let _ = oe_item408::excerpt(t);
        let _ = oe_edgar::parse_cover_shares(t);
    });
}

#[test]
fn edgar_readers_survive_damaged_files() {
    for (dir, ext) in [("edgar", "json"), ("edgar", "atom"), ("edgar", "idx")] {
        survive(dir, ext, |t| {
            let _ = oe_edgar::json::parse(t);
            let _ = oe_edgar::parse_submissions(t);
            let _ = oe_edgar::parse_history_page(t);
            let _ = oe_edgar::parse_company_tickers(t);
            let _ = oe_edgar::parse_atom_feed(t);
            let _ = oe_edgar::parse_form_index(t);
            let _ = oe_edgar::parse_frame(t);
        });
    }
    for dir in ["edgar", "proxy"] {
        survive(dir, "sgml", |t| {
            let _ = oe_edgar::parse_header_sgml(t);
            let _ = oe_edgar::extract_8k_items(t);
        });
    }
    survive("edgar", "xml", |t| {
        let _ = oe_edgar::parse_filing_summary(t);
    });
    survive("edgar", "txt", |t| {
        let _ = oe_edgar::parse_full_submission(t);
    });
}

#[test]
fn deeply_nested_input_is_refused_not_followed_to_a_stack_overflow() {
    // Run on a small stack: a parser that recurses once per level dies here
    // long before it would on the main thread.
    let t = std::thread::Builder::new()
        .stack_size(512 * 1024)
        .spawn(|| {
            let depth = 200_000;
            let json = format!("{}{}", "[".repeat(depth), "]".repeat(depth));
            let _ = oe_edgar::json::parse(&json);
            let objects = format!("{}1{}", "{\"a\":".repeat(depth), "}".repeat(depth));
            let _ = oe_edgar::json::parse(&objects);
            let xml = format!("<a>{}x{}</a>", "<b>".repeat(depth), "</b>".repeat(depth));
            let _ = oe_form4::parse(&xml);
            let _ = oe_form144::parse(&xml);
            let _ = oe_sched13::parse(&xml);
            let _ = oe_core::xml::tokenize(&xml);
            let html = "<table><tr><td>".repeat(depth);
            let _ = oe_item408::excerpt(&html);
            let _ = oe_edgar::parse_cover_shares(&html);
        })
        .unwrap();
    t.join().expect("a parser overflowed its stack or panicked");
}

#[test]
fn zip_reader_survives_damaged_archives() {
    let good = oe_bulk::zip::tests_support::write(&[
        (
            "SUB.tsv",
            b"ACCESSION_NUMBER\tFILING_DATE\n1\t2026-01-02\n",
            true,
        ),
        (
            "REPORTINGOWNER.tsv",
            b"ACCESSION_NUMBER\tRPTOWNERCIK\n1\t2\n",
            false,
        ),
    ]);
    let mut count = 0;
    for (label, d) in damaged(&good, 7, 400) {
        let r = catch_unwind(AssertUnwindSafe(|| {
            if let Ok(a) = oe_bulk::zip::Archive::open(&d) {
                let names: Vec<_> = ["SUB.tsv", "REPORTINGOWNER.tsv"]
                    .iter()
                    .filter_map(|n| a.find(n).cloned())
                    .collect();
                for e in names {
                    let _ = a.read(&e);
                }
            }
        }));
        assert!(r.is_ok(), "zip reader panicked ({label})");
        count += 1;
    }
    assert!(count > 100);
}

#[cfg(feature = "db")]
#[test]
fn house_report_pdf_reader_survives_damaged_pdfs() {
    // No real House report is stored (not redistributable): a small
    // hand-written PDF and its damaged copies stand in for one.
    let pdf = b"%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n\
2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n\
3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R>>endobj\n\
4 0 obj<</Length 44>>stream\nBT /F1 12 Tf 72 700 Td (SP Apple Inc P 01/02/2026) Tj ET\nendstream endobj\n\
trailer<</Root 1 0 R/Size 5>>\n%%EOF\n";
    for (label, d) in damaged(pdf, 13, 300) {
        let r = catch_unwind(AssertUnwindSafe(|| {
            let _ = oe_ptr::report_lines(&d);
            let _ = oe_ptr::read_report(&d);
        }));
        assert!(r.is_ok(), "PDF reader panicked ({label})");
    }
}
