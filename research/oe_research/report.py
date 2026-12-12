"""Markdown reports from a run's `results.json` (aggregate figures only)."""

from __future__ import annotations


def _s(v, signed=True, d=4):
    if v is None:
        return "—"
    return f"{v:+.{d}f}" if signed else f"{v:.{d}f}"


def capacity_report(r: dict) -> str:
    out = [
        f"# {r['study']}: run of {r['started'][:10]}",
        "",
        f"Spec SHA-256 `{r['spec_sha256'][:12]}…` · k = {r['k_comparisons']} · "
        f"{r['draws']} bootstrap draws · complete run: **{'yes' if r['complete_run'] else 'no (partial: not the study result)'}**",
        "",
        "Walk-forward years only; no lockbox case was exported. A *candidate* is never a finding: "
        "adopting one needs a new model version with a fresh forward lockbox.",
        "",
    ]
    for target, t in r["targets"].items():
        lf = t["logistic_full"]
        out += [
            f"## {target} (`{t['model_id']}`, {t['rows']:,} cases, ledger {t.get('ledger_date')})",
            "",
            f"Reference logistic full arm, pooled walk-forward: log loss {lf['ll']:.5f}, "
            f"ROC AUC {_s(lf['roc_auc'], False)}, ECE {lf['ece']:.4f}. "
            f"Python reproduces the Rust run: **{'yes' if t['reference_check']['ok'] else 'NO'}**.",
            "",
            "| Learner | Skill vs logistic full | Adjusted range | Skill vs baseline arm | ROC AUC | ECE | Years > 0 | Candidate |",
            "| --- | ---: | --- | ---: | ---: | ---: | ---: | --- |",
        ]
        for name, l in t["learners"].items():
            p, s = l["vs_logistic_full"], l["vs_logistic_base"]
            out.append(
                f"| `{name}` | {_s(p['ll_skill'])} | [{_s(p['skill_ci_low'])}, {_s(p['skill_ci_high'])}] "
                f"| {_s(s['ll_skill'])} | {_s(p['roc_auc'], False)} | {p['ece']:.4f} "
                f"| {l['positive_years']}/{len(l['per_year'])} (need {l['years_required']}) "
                f"| {'**yes**' if l['candidate'] else 'no'} |")
        out += ["", "Skill vs logistic full per year:", "",
                "| Learner | " + " | ".join(str(y['year']) for y in next(iter(t['learners'].values()))['per_year']) + " |",
                "| --- |" + " ---: |" * len(next(iter(t['learners'].values()))['per_year'])]
        for name, l in t["learners"].items():
            out.append(f"| `{name}` | " + " | ".join(_s(y["skill_vs_full"]) for y in l["per_year"]) + " |")
        out.append("")
    return "\n".join(out) + "\n"


def capacity_v2_report(r: dict) -> str:
    hw = r.get("hardware", {})
    gpu = hw.get("gpu_name") or "CPU only"
    out = [
        f"# {r['study']}: run of {r['started'][:10]}",
        "",
        f"Spec SHA-256 `{r['spec_sha256'][:12]}…` · k = {r['k_comparisons']} · "
        f"{r['draws']} bootstrap draws · hardware: {gpu} ({hw.get('cpu_count')} CPUs) · "
        f"complete run: **{'yes' if r['complete_run'] else 'no (partial: not the study result)'}**",
        "",
        "Pure SEC filings only (price-derived features stripped), purged OOF isotonic calibration, "
        "and matched-learner baselines (`Learner(x_full)` vs `Learner(x_base)`). Walk-forward years only; "
        "no lockbox case was exported. A *candidate* is never a finding: adopting one needs a new model "
        "version with a fresh forward lockbox.",
        "",
    ]
    for target, t in r["targets"].items():
        rf = t["logistic_ref_full"]
        stripped = ", ".join(t.get("stripped_price_derived", [])) or "none"
        out += [
            f"## {target} (`{t['model_id']}`, {t['rows']:,} cases, ledger {t.get('ledger_date')})",
            "",
            f"Pure-SEC features: {len(t['base_features'])} base -> {len(t['full_features'])} full "
            f"(stripped price-derived: `{stripped}`). Reference Rust logistic full arm "
            f"(`{rf.get('calibration_method')}`): LL {rf['ll']:.5f}, AUC {_s(rf['roc_auc'], False)}, "
            f"ECE {rf['ece']:.4f}. Python reproduces Rust: **{'yes' if t['reference_check']['ok'] else 'NO'}**.",
            "",
            "### Primary: matched-arm ownership/notice value-add (`Learner(full)` vs `Learner(base)`, k = "
            f"{r['k_comparisons']})",
            "",
            "| Learner | Matched skill | Adjusted range | Base vs ref base | Full vs ref full | Full vs logit_iso | ROC AUC | ECE [95% CI] | Cox slope | Yrs > 0 | Candidate |",
            "| --- | ---: | --- | ---: | ---: | ---: | ---: | --- | ---: | ---: | --- |",
        ]
        for name, l in t["learners"].items():
            m = l["matched_full_vs_base"]
            vrf = l["full_vs_ref_full"]
            vrb = l["base_vs_ref_base"]
            vli = l.get("full_vs_logit_iso")
            eb = l["ece_bootstrap_95"]
            cox = l["cox_calibration"]
            out.append(
                f"| `{name}` | {_s(m['ll_skill'])} | [{_s(m['skill_ci_low'])}, {_s(m['skill_ci_high'])}] "
                f"| {_s(vrb['ll_skill'])} | {_s(vrf['ll_skill'])} "
                f"| {_s(vli['ll_skill'] if vli else None)} "
                f"| {_s(m['roc_auc'], False)} "
                f"| {m['ece']:.4f} [{_s(eb['ci_low'], False, 3)}, {_s(eb['ci_high'], False, 3)}] "
                f"| {_s(cox['slope'], False, 2)} "
                f"| {l['positive_years_matched']}/{len(l['per_year'])} (need {l['years_required']}) "
                f"| {'**yes**' if l['candidate'] else 'no'} |"
            )

        out += ["", "### Robustness & calibration diagnostics (matched full vs base)", ""]
        out += [
            "| Learner | Unit-wt | 1/company-day | Leave top-10 cos | Singleton day | Brier Rel | Brier Res | Cox int |",
            "| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |",
        ]
        for name, l in t["learners"].items():
            rob = l["robustness"]
            bd = l["brier_decomposition"]
            cox = l["cox_calibration"]
            out.append(
                f"| `{name}` | {_s(rob.get('unit_weighted_skill'))} "
                f"| {_s(rob.get('company_day_weighted_skill'))} "
                f"| {_s(rob.get('leave_top10_companies_skill'))} "
                f"| {_s(rob.get('singleton_day_skill'))} "
                f"| {bd['reliability']:.5f} | {bd['resolution']:.5f} "
                f"| {_s(cox['intercept'], True, 3)} |"
            )

        yrs = [str(y["year"]) for y in next(iter(t["learners"].values()))["per_year"]]
        out += ["", "### Matched skill per year", "",
                "| Learner | " + " | ".join(yrs) + " |",
                "| --- |" + " ---: |" * len(yrs)]
        for name, l in t["learners"].items():
            out.append(f"| `{name}` | " + " | ".join(_s(y["matched_skill"]) for y in l["per_year"]) + " |")

        shap = t.get("shap_lgbm_free", {})
        if shap.get("mean_abs_shap"):
            rho = shap.get("mean_spearman")
            min_rho = shap.get("min_spearman")
            out += [
                "",
                f"### TreeSHAP attribution receipts (`lgbm_free`, cross-year Spearman ρ mean={_s(rho, False, 3)}, min={_s(min_rho, False, 3)})",
                "",
                "| Feature | Mean |SHAP| | Share |",
                "| --- | ---: | ---: |",
            ]
            for row in shap["mean_abs_shap"][:10]:
                out.append(f"| `{row['feature']}` | {row['mean_abs_shap']:.4f} | {100 * row['share']:.1f}% |")
        out.append("")
    return "\n".join(out) + "\n"
