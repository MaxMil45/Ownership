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
