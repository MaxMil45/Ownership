"""`python -m oe_research <command>`

    check     --exports DIR...            the Python method reproduces each export's Rust run
    capacity  --exports DIR... --out DIR  research.model_capacity@1 (optionally --learners,
                                          --years for a partial, non-study run; --threads N)
"""

from __future__ import annotations

import argparse
import sys
from pathlib import Path

from . import capacity
from .data import folds, load_export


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
    k = sub.add_parser("capacity")
    k.add_argument("--exports", nargs="+", required=True)
    k.add_argument("--out", required=True)
    k.add_argument("--learners", nargs="+")
    k.add_argument("--years", nargs="+", type=int)
    k.add_argument("--threads", type=int, default=0)
    a = ap.parse_args(argv)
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
    if a.cmd == "capacity":
        capacity.run(_exports(a.exports), a.out, a.learners, a.years, a.threads)
        return 0
    return 2


if __name__ == "__main__":
    sys.exit(main())
