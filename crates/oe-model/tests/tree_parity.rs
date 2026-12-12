//! Cross-language Python (LightGBM) <-> std-only Rust (`oe-model`) parity tests
//! on fixed fixtures (`tests/fixtures/tree_parity_v1.{artifact,expected.tsv}`).
//!
//! Covers:
//! 1. Score outputs: missing values (`NaN`, `Zero`, `None`), `default_left = true/false`,
//!    categorical splits (seen left/right, unseen `99`, negative `-1`, `NaN`), exact
//!    threshold boundaries, multi-member ensemble averaging, and isotonic calibration.
//! 2. Exact TreeSHAP parity (verified separately, not assumed from score parity).

use oe_model::{MissingPolicy, TreeArtifact, TreeNode};

const FIXTURE_ARTIFACT: &str = include_str!("fixtures/tree_parity_v1.artifact");
const FIXTURE_EXPECTED: &str = include_str!("fixtures/tree_parity_v1.expected.tsv");

struct ExpectedRow {
    row: usize,
    x_full: Vec<f64>,
    base_raw: f64,
    base_prob: f64,
    full_raw: f64,
    full_prob: f64,
    base_shap: Vec<f64>,
    full_shap: Vec<f64>,
}

fn parse_f(s: &str) -> f64 {
    if s == "nan" {
        f64::NAN
    } else {
        s.parse::<f64>().expect("valid float in fixture")
    }
}

fn parse_vec(s: &str) -> Vec<f64> {
    s.split(',').map(parse_f).collect()
}

fn load_expected() -> Vec<ExpectedRow> {
    FIXTURE_EXPECTED
        .lines()
        .skip(1)
        .filter(|l| !l.trim().is_empty())
        .map(|line| {
            let cols: Vec<&str> = line.split('\t').collect();
            assert_eq!(cols.len(), 8, "bad fixture TSV line: {line}");
            ExpectedRow {
                row: cols[0].parse().unwrap(),
                x_full: parse_vec(cols[1]),
                base_raw: parse_f(cols[2]),
                base_prob: parse_f(cols[3]),
                full_raw: parse_f(cols[4]),
                full_prob: parse_f(cols[5]),
                base_shap: parse_vec(cols[6]),
                full_shap: parse_vec(cols[7]),
            }
        })
        .collect()
}

#[test]
fn score_outputs_match_python_lightgbm_on_missing_categorical_and_calibrated_fixtures() {
    let art = TreeArtifact::parse(FIXTURE_ARTIFACT).expect("checksummed fixture parses");
    art.verify_for_model(
        "fixture.parity@1",
        &"1".repeat(64),
        &["f_nan", "f_zero"],
        &["f_nan", "f_zero", "f_none", "f_cat"],
        "2026-11-01",
    )
    .expect("fixture metadata and purge boundary verify");

    // Prove the fixture actually exercises every required split type in Rust.
    let mut saw_nan = false;
    let mut saw_zero = false;
    let mut saw_none = false;
    let mut saw_cat = false;
    let mut saw_dl_true = false;
    let mut saw_dl_false = false;
    for arm in [&art.base_arm, &art.full_arm] {
        for m in &arm.members {
            for t in &m.trees {
                for n in &t.nodes {
                    match n {
                        TreeNode::NumericSplit {
                            missing,
                            default_left,
                            ..
                        } => {
                            match missing {
                                MissingPolicy::NaN => saw_nan = true,
                                MissingPolicy::Zero => saw_zero = true,
                                MissingPolicy::None => saw_none = true,
                            }
                            if *default_left {
                                saw_dl_true = true;
                            } else {
                                saw_dl_false = true;
                            }
                        }
                        TreeNode::CategoricalSplit { .. } => saw_cat = true,
                        TreeNode::Leaf { .. } => {}
                    }
                }
            }
        }
    }
    assert!(
        saw_nan && saw_zero && saw_none && saw_cat && saw_dl_true && saw_dl_false,
        "fixture missing edge-case coverage: nan={saw_nan} zero={saw_zero} none={saw_none} cat={saw_cat} dl=({saw_dl_true},{saw_dl_false})"
    );

    let rows = load_expected();
    assert_eq!(rows.len(), 10);
    let mut max_raw_err = 0.0f64;
    let mut max_prob_err = 0.0f64;

    for r in &rows {
        let x_base = &r.x_full[..2];
        let b_raw = art.base_arm.raw_logit(x_base).unwrap();
        let b_prob = art.base_arm.predict_proba(x_base).unwrap();
        let f_raw = art.full_arm.raw_logit(&r.x_full).unwrap();
        let f_prob = art.full_arm.predict_proba(&r.x_full).unwrap();

        max_raw_err = max_raw_err
            .max((b_raw - r.base_raw).abs())
            .max((f_raw - r.full_raw).abs());
        max_prob_err = max_prob_err
            .max((b_prob - r.base_prob).abs())
            .max((f_prob - r.full_prob).abs());

        assert!(
            (b_raw - r.base_raw).abs() < 1e-12,
            "row {} base_raw mismatch: rust={b_raw} py={}",
            r.row,
            r.base_raw
        );
        assert!(
            (b_prob - r.base_prob).abs() < 1e-12,
            "row {} base_prob mismatch: rust={b_prob} py={}",
            r.row,
            r.base_prob
        );
        assert!(
            (f_raw - r.full_raw).abs() < 1e-12,
            "row {} full_raw mismatch: rust={f_raw} py={}",
            r.row,
            r.full_raw
        );
        assert!(
            (f_prob - r.full_prob).abs() < 1e-12,
            "row {} full_prob mismatch: rust={f_prob} py={}",
            r.row,
            r.full_prob
        );
    }
    assert!(max_raw_err < 1e-12, "max_raw_err={max_raw_err:e}");
    assert!(max_prob_err < 1e-12, "max_prob_err={max_prob_err:e}");
}

#[test]
fn exact_treeshap_matches_lightgbm_pred_contrib_as_separate_requirement() {
    let art = TreeArtifact::parse(FIXTURE_ARTIFACT).expect("checksummed fixture parses");
    let rows = load_expected();
    let mut max_shap_err = 0.0f64;

    for r in &rows {
        let x_base = &r.x_full[..2];
        let b_shap = art.base_arm.tree_shap(x_base).unwrap();
        let f_shap = art.full_arm.tree_shap(&r.x_full).unwrap();
        assert_eq!(b_shap.len(), r.base_shap.len());
        assert_eq!(f_shap.len(), r.full_shap.len());

        // Efficiency check: sum(SHAP + expected_value) == raw_logit.
        let b_sum: f64 = b_shap.iter().sum();
        let f_sum: f64 = f_shap.iter().sum();
        assert!(
            (b_sum - r.base_raw).abs() < 1e-12,
            "row {} base SHAP efficiency drift: sum={b_sum} raw={}",
            r.row,
            r.base_raw
        );
        assert!(
            (f_sum - r.full_raw).abs() < 1e-12,
            "row {} full SHAP efficiency drift: sum={f_sum} raw={}",
            r.row,
            r.full_raw
        );

        for (j, (&rv, &pv)) in b_shap.iter().zip(r.base_shap.iter()).enumerate() {
            let err = (rv - pv).abs();
            max_shap_err = max_shap_err.max(err);
            assert!(
                err < 1e-12,
                "row {} base_shap[{j}] mismatch: rust={rv} py={pv} (err={err:e})",
                r.row
            );
        }
        for (j, (&rv, &pv)) in f_shap.iter().zip(r.full_shap.iter()).enumerate() {
            let err = (rv - pv).abs();
            max_shap_err = max_shap_err.max(err);
            assert!(
                err < 1e-12,
                "row {} full_shap[{j}] mismatch: rust={rv} py={pv} (err={err:e})",
                r.row
            );
        }
    }
    assert!(max_shap_err < 1e-12, "max_shap_err={max_shap_err:e}");
}
