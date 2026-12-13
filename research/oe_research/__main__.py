"""`python -m oe_research <command>`

    check       --exports DIR...            the Python method reproduces each export's Rust run
    preflight   --exports DIR...            verify lockbox exclusion, Track 2 refusal, pure-SEC status
    sanitize    --exports DIR... --out DIR  copy exports stripping price-derived columns for remote runs
    capacity    --exports DIR... --out DIR  research.model_capacity@1 (legacy)
    capacity-v2 --exports DIR... --out DIR  research.model_capacity@2 (pure-SEC, matched-arm, GPU-ready)
    headroom    --exports DIR... --out DIR  research.feature_headroom@1 (Round 2 cross-filing + distress)
    sequence    --exports DIR --out DIR     research.sequence_transformer@1 (Round 3b filing-sequence Transformer)
    freeze      --exports DIR... [--out DIR] train and freeze checksummed oe.tree_ensemble.v1 artifacts
    ui-summary  [--run DIR] [--out FILE]     aggregate-only summary of a headroom run for the web app
"""

from __future__ import annotations

import argparse
import sys
from pathlib import Path

from . import artifact, capacity, capacity_v2, headroom, sequence, uisummary
from .data import (folds, load_export, load_round2_export, preflight_exports,
                   sanitize_exports_for_remote)


def _exports(paths):
    out = []
    for p in paths:
        p = Path(p)
        if (p / "meta.json").exists():
            out.append(p)
        else:
            out += sorted(d for d in p.iterdir() if (d / "meta.json").exists())
    if not out:
        raise SystemExit("no export found (run `oe model-export --all` first)")
    return out


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(prog="oe_research")
    sub = ap.add_subparsers(dest="cmd", required=True)

    c = sub.add_parser("check")
    c.add_argument("--exports", nargs="+", required=True)

    pf = sub.add_parser("preflight")
    pf.add_argument("--exports", nargs="+", required=True)
    pf.add_argument("--allow-price-derived", action="store_true")

    san = sub.add_parser("sanitize")
    san.add_argument("--exports", nargs="+", required=True)
    san.add_argument("--out", required=True)

    k = sub.add_parser("capacity")
    k.add_argument("--exports", nargs="+", required=True)
    k.add_argument("--out", required=True)
    k.add_argument("--learners", nargs="+")
    k.add_argument("--years", nargs="+", type=int)
    k.add_argument("--threads", type=int, default=0)

    k2 = sub.add_parser("capacity-v2")
    k2.add_argument("--exports", nargs="+", required=True)
    k2.add_argument("--out", required=True)
    k2.add_argument("--learners", nargs="+")
    k2.add_argument("--years", nargs="+", type=int)
    k2.add_argument("--threads", type=int, default=0)
    k2.add_argument("--cpu", action="store_true", help="Force CPU even when a GPU is available")
    k2.add_argument("--draws", type=int, default=capacity_v2.DRAWS)
    k2.add_argument("--ece-draws", type=int, default=capacity_v2.ECE_DRAWS)

    h1 = sub.add_parser("headroom")
    h1.add_argument("--exports", nargs="+", required=True)
    h1.add_argument("--out", required=True)
    h1.add_argument("--learners", nargs="+")
    h1.add_argument("--arms", nargs="+")
    h1.add_argument("--years", nargs="+", type=int)
    h1.add_argument("--threads", type=int, default=0)
    h1.add_argument("--cpu", action="store_true", help="Force CPU even when a GPU is available")
    h1.add_argument("--draws", type=int, default=headroom.DRAWS)
    h1.add_argument("--ece-draws", type=int, default=headroom.ECE_DRAWS)
    h1.add_argument("--kblocks", type=int, default=headroom.N_KBLOCKS)

    sq = sub.add_parser("sequence")
    sq.add_argument("--exports", required=True, help="Folder holding <target>.r2 and <target>.seq")
    sq.add_argument("--out", required=True)
    sq.add_argument("--targets", nargs="+", choices=["next_buyer", "sale_follows_notice"])
    sq.add_argument("--years", nargs="+", type=int)
    sq.add_argument("--threads", type=int, default=0)
    sq.add_argument("--cpu", action="store_true", help="Force CPU even when a GPU is available")
    sq.add_argument("--draws", type=int, default=sequence.DRAWS)
    sq.add_argument("--ece-draws", type=int, default=sequence.ECE_DRAWS)
    sq.add_argument("--max-hours", type=float, default=6.5,
                    help="Wall-clock budget; the run stops between folds when it is spent (spec: 12 units on L4)")
    sq.add_argument("--smoke", action="store_true",
                    help="Smoke test only: one seed, 2 epochs, no benchmarks, no evaluation (never a result)")

    fz = sub.add_parser("freeze")
    fz.add_argument("--exports", nargs="+", required=True)
    fz.add_argument("--out", help="Output folder (defaults to each export's default_artifact_path)")
    fz.add_argument("--threads", type=int, default=0)
    fz.add_argument("--kblocks", type=int, default=headroom.N_KBLOCKS)

    ui = sub.add_parser("ui-summary")
    ui.add_argument("--run", default="data/research/runs/feature_headroom.v1")
    ui.add_argument("--out", default="data/research/ui/research.json")

    a = ap.parse_args(argv)
    if a.cmd == "ui-summary":
        s = uisummary.write_summary(a.run, a.out)
        for t in s["targets"]:
            print(f"{t['target']}: {len(t['rows'])} rows, scored {t['scored_rows']}, decision {t['decision']}")
        print(f"wrote {a.out}")
        return 0
    if a.cmd == "check":
        bad = 0
        for d in _exports(a.exports):
            ex = load_export(d)
            r = capacity.check_reference(ex, folds(ex))
            print(f"{ex.target}: {'OK' if r['ok'] else 'FAILED'} pooled skill {r['pooled_ll_skill']:+.4f} "
                  f"CI {r['pooled_ci']}")
            for p in r["problems"]:
                print("   ", p)
            bad += not r["ok"]
        return 1 if bad else 0

    if a.cmd == "preflight":
        r = preflight_exports(_exports(a.exports), require_pure_sec=not a.allow_price_derived)
        for e in r["exports"]:
            print(f"{e['target']} ({e['model_id']}): {e['rows']:,} rows, max_known_on={e['max_known_on']} "
                  f"< lockbox {e['lockbox_start']}, pure_sec={e['pure_sec']}, "
                  f"price_derived={e['price_derived_columns']}")
        for p in r["problems"]:
            print("PROBLEM:", p)
        return 0 if r["ok"] else 1

    if a.cmd == "sanitize":
        r = sanitize_exports_for_remote(_exports(a.exports), a.out)
        for name, stripped in r["stripped"].items():
            print(f"sanitized {name}: stripped={stripped}")
        print("preflight pure-SEC check: OK")
        return 0

    if a.cmd == "capacity":
        capacity.run(_exports(a.exports), a.out, a.learners, a.years, a.threads)
        return 0

    if a.cmd == "capacity-v2":
        capacity_v2.run_v2(
            _exports(a.exports),
            a.out,
            learner_names=a.learners,
            years=a.years,
            threads=a.threads,
            use_gpu=False if a.cpu else None,
            draws=a.draws,
            ece_draws=a.ece_draws,
        )
        return 0

    if a.cmd == "headroom":
        headroom.run_headroom(
            _exports(a.exports),
            a.out,
            learner_names=a.learners,
            arms_filter=a.arms,
            years=a.years,
            threads=a.threads,
            use_gpu=False if a.cpu else None,
            draws=a.draws,
            ece_draws=a.ece_draws,
            n_blocks=a.kblocks,
        )
        return 0

    if a.cmd == "sequence":
        exports = Path(a.exports)
        pf = preflight_exports(sorted(d for d in exports.iterdir() if (d / "meta.json").exists()),
                               require_pure_sec=True)
        if not pf["ok"]:
            raise SystemExit("preflight failed: " + "; ".join(pf["problems"]))
        sequence.run_sequence(
            exports, a.out, targets=a.targets, years=a.years, threads=a.threads,
            use_gpu=False if a.cpu else None, draws=a.draws, ece_draws=a.ece_draws,
            epochs_cap=2 if a.smoke else sequence.MAX_EPOCHS,
            seeds=(0,) if a.smoke else sequence.SEEDS, skip_bench=a.smoke, max_hours=a.max_hours,
        )
        return 0

    if a.cmd == "freeze":
        dirs = _exports(a.exports)
        pf = preflight_exports(dirs, require_pure_sec=True)
        if not pf["ok"]:
            raise SystemExit("preflight failed: " + "; ".join(pf["problems"]))
        for d in dirs:
            ex = load_round2_export(d, require_pure_sec=True)
            m = ex.meta
            out_path = (
                Path(a.out) / f"{m['model_id'].replace('@', '.v')}.artifact"
                if a.out
                else Path(m["default_artifact_path"])
            )
            info = artifact.freeze_from_round2_export(
                ex,
                model_id=m["model_id"],
                spec_sha256=m["spec_sha256"],
                full_arm_name=m["freeze_arm"],
                lockbox_start=m["lockbox_start"],
                lockbox_end=m["lockbox_end"],
                out_path=out_path,
                method=m.get("method", "model_method@3"),
                n_blocks=a.kblocks,
                threads=a.threads,
            )
            print(
                f"froze {info['model_id']}: rows={info['train_rows']:,} pos={info['train_positives']:,} "
                f"trained_through={info['trained_through']} sha256={info['sha256'][:12]} -> {info['path']}"
            )
        return 0

    return 2


if __name__ == "__main__":
    sys.exit(main())
