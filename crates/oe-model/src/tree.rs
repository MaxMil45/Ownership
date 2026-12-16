//! Versioned, checksummed frozen tree ensemble artifact (`oe.tree_ensemble.v1`)
//! and pure standard-library Rust scorer + exact Path-Dependent TreeSHAP (ADR 0001).
//!
//! ## Wire format (`oe.tree_ensemble.v1`)
//!
//! Three `\n`-separated UTF-8 lines (trailing `\n` optional):
//! 1. `oe.tree_ensemble.v1`
//! 2. `sha256=<64 lowercase hex FIPS 180-4 SHA-256 of line 3's exact UTF-8 bytes>`
//! 3. Compact canonical JSON payload holding model metadata, `base_arm`, and `full_arm`.
//!
//! Training stays outside Rust (Python/Colab). This module verifies checksums, schema
//! version, spec SHA-256, lockbox purge separation, feature-name order, and tree
//! invariants before scoring a single case.

use crate::calibrate::{IsotonicBlock, IsotonicCalibrator};
use crate::walkforward::add_days_ymd;
use std::collections::BTreeMap;
use std::fmt;

/// Schema version tag required on line 1 and inside the JSON payload.
pub const TREE_ARTIFACT_SCHEMA: &str = "oe.tree_ensemble.v1";

/// LightGBM's `kZeroThreshold` for `missing_type == "Zero"`.
const ZERO_THRESHOLD: f64 = 1e-35;

/// Error returned when loading, verifying, or scoring a frozen tree artifact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeArtifactError(pub String);

impl fmt::Display for TreeArtifactError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for TreeArtifactError {}

/// LightGBM missing-value routing policy for numeric splits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissingPolicy {
    /// `"NaN"` (`"n"`): `NaN` routes to `default_left`; `0.0` is compared normally.
    NaN,
    /// `"Zero"` (`"z"`): `NaN` or `|x| <= 1e-35` routes to `default_left`.
    Zero,
    /// `"None"` (`"x"`): `NaN` is treated as `0.0` and compared against `threshold`.
    None,
}

/// One node in a flat binary decision tree.
#[derive(Debug, Clone, PartialEq)]
pub enum TreeNode {
    Leaf {
        value: f64,
        count: f64,
    },
    NumericSplit {
        feature: usize,
        threshold: f64,
        missing: MissingPolicy,
        default_left: bool,
        left: usize,
        right: usize,
        count: f64,
    },
    CategoricalSplit {
        feature: usize,
        /// Sorted integer category codes that route to the left child.
        categories: Vec<i64>,
        default_left: bool,
        left: usize,
        right: usize,
        count: f64,
    },
}

impl TreeNode {
    #[inline]
    fn count(&self) -> f64 {
        match *self {
            Self::Leaf { count, .. }
            | Self::NumericSplit { count, .. }
            | Self::CategoricalSplit { count, .. } => count,
        }
    }

    #[inline]
    fn go_left(&self, x: &[f64]) -> bool {
        match self {
            Self::Leaf { .. } => false,
            Self::NumericSplit {
                feature,
                threshold,
                missing,
                default_left,
                ..
            } => {
                let v = x[*feature];
                match missing {
                    MissingPolicy::NaN => {
                        if v.is_nan() {
                            *default_left
                        } else {
                            v <= *threshold
                        }
                    }
                    MissingPolicy::Zero => {
                        if v.is_nan() || v.abs() <= ZERO_THRESHOLD {
                            *default_left
                        } else {
                            v <= *threshold
                        }
                    }
                    MissingPolicy::None => {
                        let vv = if v.is_nan() { 0.0 } else { v };
                        vv <= *threshold
                    }
                }
            }
            Self::CategoricalSplit {
                feature,
                categories,
                default_left,
                ..
            } => {
                let v = x[*feature];
                if v.is_nan() {
                    return *default_left;
                }
                if !v.is_finite() || v < 0.0 {
                    return false;
                }
                let code = v as i64;
                categories.binary_search(&code).is_ok()
            }
        }
    }
}

/// One decision tree stored as a flat validated node array (root at index `0`).
#[derive(Debug, Clone, PartialEq)]
pub struct Tree {
    pub nodes: Vec<TreeNode>,
}

impl Tree {
    /// Score one feature vector, returning the leaf value (raw margin contribution).
    #[inline]
    pub fn score(&self, x: &[f64]) -> f64 {
        let mut idx = 0usize;
        loop {
            match &self.nodes[idx] {
                TreeNode::Leaf { value, .. } => return *value,
                node @ (TreeNode::NumericSplit { left, right, .. }
                | TreeNode::CategoricalSplit { left, right, .. }) => {
                    idx = if node.go_left(x) { *left } else { *right };
                }
            }
        }
    }

    /// Add this tree's exact Path-Dependent TreeSHAP contributions (Lundberg et al. 2020,
    /// Algorithm 2; matches LightGBM `pred_contrib=True` using node sample counts) into
    /// `out` of length `n_features + 1` (last entry accumulates expected value / bias).
    pub fn accumulate_tree_shap(&self, x: &[f64], out: &mut [f64]) {
        let d = out.len() - 1;
        self.shap_recurse(0, x, &[], 1.0, 1.0, -1, out);
        let root_count = self.nodes[0].count();
        if root_count > 0.0 {
            out[d] += self.expected_sum(0) / root_count;
        }
    }

    fn expected_sum(&self, idx: usize) -> f64 {
        match &self.nodes[idx] {
            TreeNode::Leaf { value, count } => *value * *count,
            TreeNode::NumericSplit { left, right, .. }
            | TreeNode::CategoricalSplit { left, right, .. } => {
                self.expected_sum(*left) + self.expected_sum(*right)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn shap_recurse(
        &self,
        idx: usize,
        x: &[f64],
        path: &[PathElem],
        pz: f64,
        po: f64,
        pi: isize,
        out: &mut [f64],
    ) {
        let mut ext = extend_path(path, pz, po, pi);
        match &self.nodes[idx] {
            TreeNode::Leaf { value, .. } => {
                for i in 1..ext.len() {
                    let w = unwound_path_sum(&ext, i);
                    let feat = ext[i].feature as usize;
                    out[feat] += w * (ext[i].one - ext[i].zero) * *value;
                }
            }
            node @ (TreeNode::NumericSplit {
                feature,
                left,
                right,
                count,
                ..
            }
            | TreeNode::CategoricalSplit {
                feature,
                left,
                right,
                count,
                ..
            }) => {
                let (hot, cold) = if node.go_left(x) {
                    (*left, *right)
                } else {
                    (*right, *left)
                };
                let mut iz = 1.0;
                let mut io = 1.0;
                let feat_i = *feature as isize;
                if let Some(k) = ext.iter().skip(1).position(|e| e.feature == feat_i) {
                    let pos = k + 1;
                    iz = ext[pos].zero;
                    io = ext[pos].one;
                    ext = unwind_path(&ext, pos);
                }
                let c_hot = self.nodes[hot].count();
                let c_cold = self.nodes[cold].count();
                let c_nd = *count;
                self.shap_recurse(hot, x, &ext, iz * c_hot / c_nd, io, feat_i, out);
                self.shap_recurse(cold, x, &ext, iz * c_cold / c_nd, 0.0, feat_i, out);
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct PathElem {
    feature: isize,
    zero: f64,
    one: f64,
    weight: f64,
}

fn extend_path(path: &[PathElem], pz: f64, po: f64, pi: isize) -> Vec<PathElem> {
    let m = path.len();
    let mut out = Vec::with_capacity(m + 1);
    out.extend_from_slice(path);
    out.push(PathElem {
        feature: pi,
        zero: pz,
        one: po,
        weight: if m == 0 { 1.0 } else { 0.0 },
    });
    for i in (0..m).rev() {
        let w = out[i].weight;
        let denom = (m + 1) as f64;
        out[i + 1].weight += po * w * ((i + 1) as f64) / denom;
        out[i].weight = pz * w * ((m - i) as f64) / denom;
    }
    out
}

fn unwind_path(path: &[PathElem], idx: usize) -> Vec<PathElem> {
    let m = path.len() - 1;
    let pz = path[idx].zero;
    let po = path[idx].one;
    let mut out: Vec<PathElem> = path[..m].to_vec();
    for j in idx..m {
        out[j].feature = path[j + 1].feature;
        out[j].zero = path[j + 1].zero;
        out[j].one = path[j + 1].one;
    }
    let mut n = path[m].weight;
    let denom = (m + 1) as f64;
    for i in (0..m).rev() {
        if po != 0.0 {
            let t = out[i].weight;
            out[i].weight = n * denom / (((i + 1) as f64) * po);
            n = t - out[i].weight * pz * ((m - i) as f64) / denom;
        } else if pz != 0.0 {
            out[i].weight = (out[i].weight * denom) / (pz * ((m - i) as f64));
        } else {
            out[i].weight = 0.0;
        }
    }
    out
}

fn unwound_path_sum(path: &[PathElem], idx: usize) -> f64 {
    let m = path.len() - 1;
    let pz = path[idx].zero;
    let po = path[idx].one;
    let mut n = path[m].weight;
    let mut total = 0.0;
    let denom = (m + 1) as f64;
    for i in (0..m).rev() {
        if po != 0.0 {
            let t = path[i].weight;
            let w = n * denom / (((i + 1) as f64) * po);
            total += w;
            n = t - w * pz * ((m - i) as f64) / denom;
        } else if pz != 0.0 {
            total += (path[i].weight * denom) / (pz * ((m - i) as f64));
        }
    }
    total
}

/// One boosted-tree member inside a Purged Blocked K-Fold Ensemble.
#[derive(Debug, Clone, PartialEq)]
pub struct BoostedTrees {
    pub num_rounds: usize,
    pub trees: Vec<Tree>,
}

impl BoostedTrees {
    #[inline]
    pub fn raw_logit(&self, x: &[f64]) -> f64 {
        self.trees.iter().map(|t| t.score(x)).sum()
    }

    pub fn tree_shap(&self, x: &[f64], n_features: usize) -> Vec<f64> {
        let mut out = vec![0.0; n_features + 1];
        for t in &self.trees {
            t.accumulate_tree_shap(x, &mut out);
        }
        out
    }
}

/// One calibrated ensemble arm (`base_arm` or `full_arm`) inside a frozen artifact.
#[derive(Debug, Clone, PartialEq)]
pub struct TreeEnsembleArm {
    pub feature_names: Vec<String>,
    pub categorical_features: Vec<usize>,
    pub members: Vec<BoostedTrees>,
    pub calibrator: IsotonicCalibrator,
}

impl TreeEnsembleArm {
    /// Mean raw logit across the `K` ensemble members.
    pub fn raw_logit(&self, x: &[f64]) -> Result<f64, TreeArtifactError> {
        if x.len() != self.feature_names.len() {
            return Err(TreeArtifactError(format!(
                "feature length mismatch: expected {}, got {}",
                self.feature_names.len(),
                x.len()
            )));
        }
        let sum: f64 = self.members.iter().map(|m| m.raw_logit(x)).sum();
        Ok(sum / (self.members.len() as f64))
    }

    /// Calibrated probability `Isotonic(mean_k raw_logit_k(x))`.
    pub fn predict_proba(&self, x: &[f64]) -> Result<f64, TreeArtifactError> {
        Ok(self.calibrator.apply(self.raw_logit(x)?))
    }

    /// Exact Path-Dependent TreeSHAP contributions averaged across the `K` ensemble
    /// members. Returns a vector of length `feature_names.len() + 1` whose last element
    /// is the expected raw logit (bias) and whose sum equals `raw_logit(x)`.
    pub fn tree_shap(&self, x: &[f64]) -> Result<Vec<f64>, TreeArtifactError> {
        if x.len() != self.feature_names.len() {
            return Err(TreeArtifactError(format!(
                "feature length mismatch: expected {}, got {}",
                self.feature_names.len(),
                x.len()
            )));
        }
        let d = self.feature_names.len();
        let mut acc = vec![0.0; d + 1];
        for m in &self.members {
            let s = m.tree_shap(x, d);
            for (a, b) in acc.iter_mut().zip(s.iter()) {
                *a += *b;
            }
        }
        let k = self.members.len() as f64;
        for a in &mut acc {
            *a /= k;
        }
        Ok(acc)
    }
}

/// Complete verified frozen model artifact (`oe.tree_ensemble.v1`).
#[derive(Debug, Clone, PartialEq)]
pub struct TreeArtifact {
    pub schema: String,
    pub payload_sha256: String,
    pub model_id: String,
    pub spec_sha256: String,
    pub method: String,
    pub trained_through: String,
    pub lockbox_start: String,
    pub lockbox_end: String,
    pub horizon_days: i32,
    pub embargo_days: i32,
    pub n_blocks: usize,
    pub train_rows: usize,
    pub train_positives: usize,
    pub base_arm: TreeEnsembleArm,
    pub full_arm: TreeEnsembleArm,
}

impl TreeArtifact {
    /// Parse and cryptographically verify an `oe.tree_ensemble.v1` artifact file.
    pub fn parse(text: &str) -> Result<Self, TreeArtifactError> {
        let mut lines = text.lines();
        let header = lines
            .next()
            .ok_or_else(|| TreeArtifactError("empty tree artifact".into()))?
            .trim_end_matches('\r');
        if header != TREE_ARTIFACT_SCHEMA {
            return Err(TreeArtifactError(format!(
                "unsupported tree artifact schema {header:?} (expected {TREE_ARTIFACT_SCHEMA:?})"
            )));
        }
        let sha_line = lines
            .next()
            .ok_or_else(|| TreeArtifactError("missing sha256 header line".into()))?
            .trim_end_matches('\r');
        let expected_sha = sha_line.strip_prefix("sha256=").ok_or_else(|| {
            TreeArtifactError(format!("expected 'sha256=<hex>' line, got {sha_line:?}"))
        })?;
        if expected_sha.len() != 64 || !expected_sha.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(TreeArtifactError(format!(
                "malformed sha256 digest {expected_sha:?}"
            )));
        }
        let payload_line = lines
            .next()
            .ok_or_else(|| TreeArtifactError("missing JSON payload line".into()))?
            .trim_end_matches('\r');
        if let Some(extra) = lines.next() {
            if !extra.trim().is_empty() {
                return Err(TreeArtifactError(
                    "unexpected trailing content after JSON payload".into(),
                ));
            }
        }
        let actual_sha = sha256_hex(payload_line.as_bytes());
        if !actual_sha.eq_ignore_ascii_case(expected_sha) {
            return Err(TreeArtifactError(format!(
                "artifact checksum mismatch: header={expected_sha}, computed={actual_sha}"
            )));
        }
        let root = parse_json(payload_line)?;
        let obj = root.as_obj()?;
        let schema = req_str(obj, "schema")?;
        if schema != TREE_ARTIFACT_SCHEMA {
            return Err(TreeArtifactError(format!(
                "payload schema mismatch {schema:?} (expected {TREE_ARTIFACT_SCHEMA:?})"
            )));
        }
        let model_id = req_str(obj, "model_id")?;
        let spec_sha256 = req_str(obj, "spec_sha256")?;
        let method = req_str(obj, "method")?;
        let trained_through = req_str(obj, "trained_through")?;
        let lockbox_start = req_str(obj, "lockbox_start")?;
        let lockbox_end = req_str(obj, "lockbox_end")?;
        let horizon_days = req_i64(obj, "horizon_days")? as i32;
        let embargo_days = req_i64(obj, "embargo_days")? as i32;
        let n_blocks = req_usize(obj, "n_blocks")?;
        let prov = req_obj(obj, "provenance")?;
        let train_rows = req_usize(prov, "train_rows")?;
        let train_positives = req_usize(prov, "train_positives")?;
        let base_arm = parse_arm(req_obj(obj, "base_arm")?)?;
        let full_arm = parse_arm(req_obj(obj, "full_arm")?)?;

        Ok(Self {
            schema,
            payload_sha256: actual_sha,
            model_id,
            spec_sha256,
            method,
            trained_through,
            lockbox_start,
            lockbox_end,
            horizon_days,
            embargo_days,
            n_blocks,
            train_rows,
            train_positives,
            base_arm,
            full_arm,
        })
    }

    /// Verify that this artifact matches the expected pre-registered model spec,
    /// feature lists, and lockbox purge/embargo boundary before scoring any case.
    pub fn verify_for_model(
        &self,
        expected_model_id: &str,
        expected_spec_sha256: &str,
        expected_base_names: &[&str],
        expected_full_names: &[&str],
        expected_lockbox_start: &str,
    ) -> Result<(), TreeArtifactError> {
        if self.model_id != expected_model_id {
            return Err(TreeArtifactError(format!(
                "artifact model_id {:?} does not match expected {:?}",
                self.model_id, expected_model_id
            )));
        }
        if !self.spec_sha256.eq_ignore_ascii_case(expected_spec_sha256) {
            return Err(TreeArtifactError(format!(
                "artifact spec_sha256 {} does not match committed spec {}",
                self.spec_sha256, expected_spec_sha256
            )));
        }
        if self.lockbox_start != expected_lockbox_start {
            return Err(TreeArtifactError(format!(
                "artifact lockbox_start {:?} does not match expected {:?}",
                self.lockbox_start, expected_lockbox_start
            )));
        }
        if self.horizon_days < 0 || self.embargo_days < 0 {
            return Err(TreeArtifactError(format!(
                "artifact has negative horizon/embargo ({}/{})",
                self.horizon_days, self.embargo_days
            )));
        }
        let ymd_ok = |s: &str| {
            let b = s.as_bytes();
            b.len() == 10
                && b[4] == b'-'
                && b[7] == b'-'
                && b.iter()
                    .enumerate()
                    .all(|(i, &c)| i == 4 || i == 7 || c.is_ascii_digit())
        };
        if !ymd_ok(&self.trained_through) || !ymd_ok(expected_lockbox_start) {
            return Err(TreeArtifactError(format!(
                "invalid date in artifact trained_through {:?} or lockbox_start {:?}",
                self.trained_through, expected_lockbox_start
            )));
        }
        let max_train_day = add_days_ymd(
            expected_lockbox_start,
            -(self.horizon_days + self.embargo_days + 1),
        );
        if self.trained_through.as_str() > max_train_day.as_str() {
            return Err(TreeArtifactError(format!(
                "artifact trained_through {} breaches lockbox purge/embargo cutoff {} (lockbox_start={})",
                self.trained_through, max_train_day, expected_lockbox_start
            )));
        }
        let base_actual: Vec<&str> = self
            .base_arm
            .feature_names
            .iter()
            .map(String::as_str)
            .collect();
        if base_actual != expected_base_names {
            return Err(TreeArtifactError(format!(
                "base_arm feature_names mismatch: artifact={base_actual:?}, expected={expected_base_names:?}"
            )));
        }
        let full_actual: Vec<&str> = self
            .full_arm
            .feature_names
            .iter()
            .map(String::as_str)
            .collect();
        if full_actual != expected_full_names {
            return Err(TreeArtifactError(format!(
                "full_arm feature_names mismatch: artifact={full_actual:?}, expected={expected_full_names:?}"
            )));
        }
        Ok(())
    }
}

fn parse_arm(obj: &BTreeMap<String, JsonVal>) -> Result<TreeEnsembleArm, TreeArtifactError> {
    let feature_names: Vec<String> = req_arr(obj, "feature_names")?
        .iter()
        .map(|v| v.as_str().map(str::to_string))
        .collect::<Result<_, _>>()?;
    if feature_names.is_empty() {
        return Err(TreeArtifactError("arm has zero features".into()));
    }
    let categorical_features: Vec<usize> = match obj.get("categorical_features") {
        Some(v) => v
            .as_arr()?
            .iter()
            .map(|x| x.as_usize())
            .collect::<Result<_, _>>()?,
        None => Vec::new(),
    };
    for &c in &categorical_features {
        if c >= feature_names.len() {
            return Err(TreeArtifactError(format!(
                "categorical feature index {c} out of range (n_features={})",
                feature_names.len()
            )));
        }
    }
    let cal_obj = req_obj(obj, "calibrator")?;
    let raised = req_usize(cal_obj, "raised")?;
    let mut blocks: Vec<IsotonicBlock> = Vec::new();
    for bv in req_arr(cal_obj, "blocks")? {
        let bo = bv.as_obj()?;
        let mean_logit = req_f64(bo, "mean_logit")?;
        let prob = req_f64(bo, "prob")?;
        if !mean_logit.is_finite() {
            return Err(TreeArtifactError(
                "calibrator block mean_logit is not finite".into(),
            ));
        }
        if !(prob.is_finite() && (0.0..=1.0).contains(&prob)) {
            return Err(TreeArtifactError(format!(
                "calibrator block prob {prob} outside [0, 1]"
            )));
        }
        if let Some(prev) = blocks.last() {
            if mean_logit <= prev.mean_logit {
                return Err(TreeArtifactError(
                    "calibrator blocks must have strictly increasing mean_logit".into(),
                ));
            }
        }
        blocks.push(IsotonicBlock {
            mean_logit,
            cases: req_usize(bo, "cases")?,
            positives: req_usize(bo, "positives")?,
            prob,
        });
    }
    let calibrator = IsotonicCalibrator { blocks, raised };

    let members_arr = req_arr(obj, "members")?;
    if members_arr.is_empty() {
        return Err(TreeArtifactError("arm has zero ensemble members".into()));
    }
    let mut members = Vec::with_capacity(members_arr.len());
    for mv in members_arr {
        let mo = mv.as_obj()?;
        let num_rounds = req_usize(mo, "num_rounds")?;
        let trees_arr = req_arr(mo, "trees")?;
        if trees_arr.is_empty() {
            return Err(TreeArtifactError("ensemble member has zero trees".into()));
        }
        let mut trees = Vec::with_capacity(trees_arr.len());
        for tv in trees_arr {
            trees.push(parse_tree(tv.as_obj()?, feature_names.len())?);
        }
        members.push(BoostedTrees { num_rounds, trees });
    }
    Ok(TreeEnsembleArm {
        feature_names,
        categorical_features,
        members,
        calibrator,
    })
}

fn parse_tree(
    obj: &BTreeMap<String, JsonVal>,
    n_features: usize,
) -> Result<Tree, TreeArtifactError> {
    let nodes_arr = req_arr(obj, "nodes")?;
    if nodes_arr.is_empty() {
        return Err(TreeArtifactError("tree has zero nodes".into()));
    }
    let mut nodes = Vec::with_capacity(nodes_arr.len());
    for nv in nodes_arr {
        let no = nv.as_obj()?;
        let kind = req_str(no, "k")?;
        match kind.as_str() {
            "l" => {
                let value = req_f64(no, "v")?;
                let count = req_f64(no, "c")?;
                if !value.is_finite() || !(count.is_finite() && count >= 0.0) {
                    return Err(TreeArtifactError("leaf value/count invalid".into()));
                }
                nodes.push(TreeNode::Leaf { value, count });
            }
            "n" => {
                let feature = req_usize(no, "f")?;
                if feature >= n_features {
                    return Err(TreeArtifactError(format!(
                        "numeric split feature {feature} >= {n_features}"
                    )));
                }
                let missing = match req_str(no, "m")?.as_str() {
                    "n" => MissingPolicy::NaN,
                    "z" => MissingPolicy::Zero,
                    "x" => MissingPolicy::None,
                    other => {
                        return Err(TreeArtifactError(format!(
                            "unknown missing policy {other:?}"
                        )));
                    }
                };
                let threshold = req_f64(no, "t")?;
                let count = req_f64(no, "c")?;
                if !threshold.is_finite() || !(count.is_finite() && count > 0.0) {
                    return Err(TreeArtifactError(
                        "numeric split threshold/count invalid".into(),
                    ));
                }
                nodes.push(TreeNode::NumericSplit {
                    feature,
                    threshold,
                    missing,
                    default_left: req_bool(no, "d")?,
                    left: req_usize(no, "l")?,
                    right: req_usize(no, "r")?,
                    count,
                });
            }
            "c" => {
                let feature = req_usize(no, "f")?;
                if feature >= n_features {
                    return Err(TreeArtifactError(format!(
                        "categorical split feature {feature} >= {n_features}"
                    )));
                }
                let mut cats: Vec<i64> = req_arr(no, "cats")?
                    .iter()
                    .map(|v| v.as_i64())
                    .collect::<Result<_, _>>()?;
                cats.sort_unstable();
                cats.dedup();
                let count = req_f64(no, "c")?;
                if !(count.is_finite() && count > 0.0) {
                    return Err(TreeArtifactError("categorical split count invalid".into()));
                }
                nodes.push(TreeNode::CategoricalSplit {
                    feature,
                    categories: cats,
                    default_left: req_bool(no, "d")?,
                    left: req_usize(no, "l")?,
                    right: req_usize(no, "r")?,
                    count,
                });
            }
            other => {
                return Err(TreeArtifactError(format!(
                    "unknown tree node kind {other:?}"
                )));
            }
        }
    }
    // Validate tree bounds and acyclicity from root 0.
    let mut visited = vec![0u8; nodes.len()];
    validate_tree_dag(&nodes, 0, &mut visited)?;
    Ok(Tree { nodes })
}

fn validate_tree_dag(
    nodes: &[TreeNode],
    idx: usize,
    state: &mut [u8],
) -> Result<(), TreeArtifactError> {
    if idx >= nodes.len() {
        return Err(TreeArtifactError(format!(
            "tree child index {idx} out of bounds (len={})",
            nodes.len()
        )));
    }
    if state[idx] == 1 {
        return Err(TreeArtifactError(format!(
            "cycle detected at tree node {idx}"
        )));
    }
    if state[idx] == 2 {
        return Ok(());
    }
    state[idx] = 1;
    if let TreeNode::NumericSplit { left, right, .. }
    | TreeNode::CategoricalSplit { left, right, .. } = nodes[idx]
    {
        validate_tree_dag(nodes, left, state)?;
        validate_tree_dag(nodes, right, state)?;
    }
    state[idx] = 2;
    Ok(())
}

// ------------------------------------------------------------------ std-only SHA-256

const SHA_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

const SHA_H0: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

fn sha_compress(state: &mut [u32; 8], block: &[u8; 64]) {
    let mut w = [0u32; 64];
    for (i, word) in block.as_chunks::<4>().0.iter().enumerate() {
        w[i] = u32::from_be_bytes(*word);
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for i in 0..64 {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ (!e & g);
        let t1 = h
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(SHA_K[i])
            .wrapping_add(w[i]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let t2 = s0.wrapping_add(maj);
        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(t1);
        d = c;
        c = b;
        b = a;
        a = t1.wrapping_add(t2);
    }
    for (s, v) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
        *s = s.wrapping_add(v);
    }
}

/// FIPS 180-4 SHA-256 digest as 64 lowercase hex characters (std-only).
pub fn sha256_hex(data: &[u8]) -> String {
    let mut state = SHA_H0;
    let (blocks, rest) = data.as_chunks::<64>();
    for block in blocks {
        sha_compress(&mut state, block);
    }
    let mut tail = rest.to_vec();
    tail.push(0x80);
    while tail.len() % 64 != 56 {
        tail.push(0);
    }
    tail.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    let (tail_blocks, left) = tail.as_chunks::<64>();
    debug_assert!(left.is_empty());
    for block in tail_blocks {
        sha_compress(&mut state, block);
    }
    state.iter().map(|w| format!("{w:08x}")).collect()
}

// ------------------------------------------------------------------ std-only JSON parser

#[derive(Debug)]
enum JsonVal {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<JsonVal>),
    Obj(BTreeMap<String, JsonVal>),
}

impl JsonVal {
    fn as_obj(&self) -> Result<&BTreeMap<String, JsonVal>, TreeArtifactError> {
        match self {
            Self::Obj(m) => Ok(m),
            _ => Err(TreeArtifactError("expected JSON object".into())),
        }
    }
    fn as_arr(&self) -> Result<&[JsonVal], TreeArtifactError> {
        match self {
            Self::Arr(a) => Ok(a),
            _ => Err(TreeArtifactError("expected JSON array".into())),
        }
    }
    fn as_str(&self) -> Result<&str, TreeArtifactError> {
        match self {
            Self::Str(s) => Ok(s),
            _ => Err(TreeArtifactError("expected JSON string".into())),
        }
    }
    fn as_bool(&self) -> Result<bool, TreeArtifactError> {
        match self {
            Self::Bool(b) => Ok(*b),
            _ => Err(TreeArtifactError("expected JSON bool".into())),
        }
    }
    fn as_f64(&self) -> Result<f64, TreeArtifactError> {
        match self {
            Self::Num(n) => Ok(*n),
            _ => Err(TreeArtifactError("expected JSON number".into())),
        }
    }
    fn as_i64(&self) -> Result<i64, TreeArtifactError> {
        let n = self.as_f64()?;
        if !n.is_finite() || n.fract() != 0.0 {
            return Err(TreeArtifactError(format!("expected integer, got {n}")));
        }
        Ok(n as i64)
    }
    fn as_usize(&self) -> Result<usize, TreeArtifactError> {
        let n = self.as_i64()?;
        if n < 0 {
            return Err(TreeArtifactError(format!(
                "expected non-negative integer, got {n}"
            )));
        }
        Ok(n as usize)
    }
}

fn req<'a>(
    obj: &'a BTreeMap<String, JsonVal>,
    key: &str,
) -> Result<&'a JsonVal, TreeArtifactError> {
    obj.get(key)
        .ok_or_else(|| TreeArtifactError(format!("missing JSON field {key:?}")))
}
fn req_obj<'a>(
    obj: &'a BTreeMap<String, JsonVal>,
    key: &str,
) -> Result<&'a BTreeMap<String, JsonVal>, TreeArtifactError> {
    req(obj, key)?.as_obj()
}
fn req_arr<'a>(
    obj: &'a BTreeMap<String, JsonVal>,
    key: &str,
) -> Result<&'a [JsonVal], TreeArtifactError> {
    req(obj, key)?.as_arr()
}
fn req_str(obj: &BTreeMap<String, JsonVal>, key: &str) -> Result<String, TreeArtifactError> {
    Ok(req(obj, key)?.as_str()?.to_string())
}
fn req_bool(obj: &BTreeMap<String, JsonVal>, key: &str) -> Result<bool, TreeArtifactError> {
    req(obj, key)?.as_bool()
}
fn req_f64(obj: &BTreeMap<String, JsonVal>, key: &str) -> Result<f64, TreeArtifactError> {
    req(obj, key)?.as_f64()
}
fn req_i64(obj: &BTreeMap<String, JsonVal>, key: &str) -> Result<i64, TreeArtifactError> {
    req(obj, key)?.as_i64()
}
fn req_usize(obj: &BTreeMap<String, JsonVal>, key: &str) -> Result<usize, TreeArtifactError> {
    req(obj, key)?.as_usize()
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

fn parse_json(s: &str) -> Result<JsonVal, TreeArtifactError> {
    let mut p = JsonParser {
        bytes: s.as_bytes(),
        pos: 0,
    };
    let val = p.parse_value(0)?;
    p.skip_ws();
    if p.pos != p.bytes.len() {
        return Err(TreeArtifactError(format!(
            "trailing JSON bytes at offset {}",
            p.pos
        )));
    }
    Ok(val)
}

impl<'a> JsonParser<'a> {
    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn parse_value(&mut self, depth: usize) -> Result<JsonVal, TreeArtifactError> {
        if depth > 64 {
            return Err(TreeArtifactError("JSON nesting depth exceeded".into()));
        }
        self.skip_ws();
        match self.peek() {
            Some(b'{') => self.parse_obj(depth + 1),
            Some(b'[') => self.parse_arr(depth + 1),
            Some(b'"') => self.parse_str().map(JsonVal::Str),
            Some(b't') => {
                self.expect_lit(b"true")?;
                Ok(JsonVal::Bool(true))
            }
            Some(b'f') => {
                self.expect_lit(b"false")?;
                Ok(JsonVal::Bool(false))
            }
            Some(b'n') => {
                self.expect_lit(b"null")?;
                Ok(JsonVal::Null)
            }
            Some(b'-' | b'0'..=b'9') => self.parse_num().map(JsonVal::Num),
            other => Err(TreeArtifactError(format!(
                "unexpected JSON byte {other:?} at offset {}",
                self.pos
            ))),
        }
    }

    fn expect_lit(&mut self, lit: &[u8]) -> Result<(), TreeArtifactError> {
        if self.bytes[self.pos..].starts_with(lit) {
            self.pos += lit.len();
            Ok(())
        } else {
            Err(TreeArtifactError(format!(
                "expected {:?} at offset {}",
                std::str::from_utf8(lit).unwrap_or("?"),
                self.pos
            )))
        }
    }

    fn parse_obj(&mut self, depth: usize) -> Result<JsonVal, TreeArtifactError> {
        self.pos += 1; // '{'
        let mut map = BTreeMap::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsonVal::Obj(map));
        }
        loop {
            self.skip_ws();
            let key = self.parse_str()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(TreeArtifactError(format!(
                    "expected ':' at offset {}",
                    self.pos
                )));
            }
            self.pos += 1;
            let val = self.parse_value(depth)?;
            map.insert(key, val);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(JsonVal::Obj(map));
                }
                _ => {
                    return Err(TreeArtifactError(format!(
                        "expected ',' or '}}' at offset {}",
                        self.pos
                    )));
                }
            }
        }
    }

    fn parse_arr(&mut self, depth: usize) -> Result<JsonVal, TreeArtifactError> {
        self.pos += 1; // '['
        let mut arr = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsonVal::Arr(arr));
        }
        loop {
            arr.push(self.parse_value(depth)?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(JsonVal::Arr(arr));
                }
                _ => {
                    return Err(TreeArtifactError(format!(
                        "expected ',' or ']' at offset {}",
                        self.pos
                    )));
                }
            }
        }
    }

    fn parse_str(&mut self) -> Result<String, TreeArtifactError> {
        if self.peek() != Some(b'"') {
            return Err(TreeArtifactError(format!(
                "expected '\"' at offset {}",
                self.pos
            )));
        }
        self.pos += 1;
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b == b'"' {
                self.pos += 1;
                return Ok(out);
            }
            if b == b'\\' {
                self.pos += 1;
                let esc = *self
                    .bytes
                    .get(self.pos)
                    .ok_or_else(|| TreeArtifactError("truncated string escape".into()))?;
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000C}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let hex = std::str::from_utf8(
                            self.bytes
                                .get(self.pos..self.pos + 4)
                                .ok_or_else(|| TreeArtifactError("truncated \\u escape".into()))?,
                        )
                        .map_err(|_| TreeArtifactError("bad \\u escape".into()))?;
                        let cp = u32::from_str_radix(hex, 16)
                            .map_err(|_| TreeArtifactError("bad \\u hex".into()))?;
                        self.pos += 4;
                        let ch = char::from_u32(cp)
                            .ok_or_else(|| TreeArtifactError("invalid unicode scalar".into()))?;
                        out.push(ch);
                    }
                    _ => {
                        return Err(TreeArtifactError(format!(
                            "unknown escape \\{}",
                            esc as char
                        )))
                    }
                }
            } else if b < 0x80 {
                out.push(b as char);
                self.pos += 1;
            } else {
                let s = std::str::from_utf8(&self.bytes[self.pos..])
                    .map_err(|_| TreeArtifactError("invalid UTF-8 in JSON string".into()))?;
                let ch = s.chars().next().unwrap();
                out.push(ch);
                self.pos += ch.len_utf8();
            }
        }
        Err(TreeArtifactError("unterminated JSON string".into()))
    }

    fn parse_num(&mut self) -> Result<f64, TreeArtifactError> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.pos += 1;
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        let s = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| TreeArtifactError("invalid number bytes".into()))?;
        s.parse::<f64>()
            .map_err(|_| TreeArtifactError(format!("invalid JSON number {s:?}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_and_schema_reject_tampering() {
        let payload = r#"{"base_arm":{"calibrator":{"blocks":[{"cases":100,"mean_logit":0.0,"positives":50,"prob":0.5}],"raised":0},"categorical_features":[],"feature_names":["a"],"members":[{"num_rounds":1,"trees":[{"nodes":[{"c":100.0,"k":"l","v":0.25}]}]}]},"embargo_days":30,"full_arm":{"calibrator":{"blocks":[{"cases":100,"mean_logit":0.0,"positives":50,"prob":0.5}],"raised":0},"categorical_features":[],"feature_names":["a","b"],"members":[{"num_rounds":1,"trees":[{"nodes":[{"c":100.0,"k":"l","v":0.5}]}]}]},"horizon_days":30,"lockbox_end":"2027-10-31","lockbox_start":"2026-11-01","method":"model_method@3","model_id":"test.m@1","n_blocks":4,"provenance":{"lightgbm":"4.7.0","python":"3.13","train_positives":50,"train_rows":100,"trained_at":"2026-12-12"},"schema":"oe.tree_ensemble.v1","spec_sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","trained_through":"2026-09-01"}"#;
        let sha = sha256_hex(payload.as_bytes());
        let ok_text = format!("{TREE_ARTIFACT_SCHEMA}\nsha256={sha}\n{payload}\n");
        let art = TreeArtifact::parse(&ok_text).expect("valid artifact parses");
        assert_eq!(art.base_arm.raw_logit(&[1.0]).unwrap(), 0.25);
        assert_eq!(art.full_arm.raw_logit(&[1.0, 2.0]).unwrap(), 0.5);

        // Tamper one digit in payload -> checksum must fail.
        let bad = ok_text.replace("0.25", "0.26");
        let err = TreeArtifact::parse(&bad).unwrap_err();
        assert!(err.0.contains("checksum mismatch"), "{err}");

        // Breach purge cutoff -> verify_for_model must fail.
        let mut late = art.clone();
        late.trained_through = "2026-09-02".into();
        let err = late
            .verify_for_model(
                "test.m@1",
                "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                &["a"],
                &["a", "b"],
                "2026-11-01",
            )
            .unwrap_err();
        assert!(err.0.contains("purge/embargo"), "{err}");
    }
}
