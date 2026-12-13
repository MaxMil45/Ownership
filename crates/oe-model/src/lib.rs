//! Pre-registered research models (ADR 0016, `model_method@1` and `@2`).
//!
//! Pure standard-library Rust (ADR 0001): coordinate-descent L2 logistic
//! regression with optional sign constraints, out-of-fold Platt scaling
//! (`@1`) or isotonic calibration (`@2`),
//! empirical-Bayes shrinkage, proper scoring rules (`LL_skill`, Brier skill,
//! ROC AUC, 10-bin ECE), two-way `(month × company)` bootstrap CIs, purged +
//! embargoed expanding walk-forward validation, and live scorecard decay checks.

pub mod calibrate;
pub mod forward;
pub mod logistic;
pub mod metrics;
pub mod tree;
pub mod walkforward;

pub use calibrate::{
    beta_binomial_shrink, normal_normal_shrink, CalibrationKind, Calibrator, IsotonicBlock,
    IsotonicCalibrator, PlattCalibrator, ISOTONIC_MIN_CASES,
};
pub use forward::{
    decode_features, encode_features, log_coverage_ok, logged_in_time, missing_business_days,
    us_federal_holidays, verify_chain, FreezeRegistration, LogRow, CHAIN_GENESIS,
};
pub use logistic::{
    fit_logistic, fit_logistic_fixed, logit, sigmoid, LogisticModel, SignConstraint,
    DEFAULT_LAMBDAS,
};
pub use metrics::{
    brier_score, brier_skill, ece_and_reliability, fnv1a_64, log_loss, log_loss_skill, roc_auc,
    two_way_bootstrap_skill, ReliabilityBin, SkillSummary, PROB_EPS,
};
pub use tree::{
    BoostedTrees, MissingPolicy, Tree, TreeArtifact, TreeArtifactError, TreeEnsembleArm, TreeNode,
    TREE_ARTIFACT_SCHEMA,
};
pub use walkforward::{
    add_days_ymd, evaluate_model, live_scorecard_no_edge, CasePrediction, EvalConfig,
    EvaluationReport, FoldResult, LiveQuarter, LockboxGate, Sample, Verdict,
};
