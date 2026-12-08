"""Render the scanned House reports to page images for house.scan@1
(ADR 0011 addendum 1) and draw the pilot and gate samples.

Needs PyMuPDF (`pip install pymupdf`), the maintainer's local install; it is
not a project dependency. Writes only under data/officials/house-scans/:

  pages/<doc_id>/p<n>.png   every page, 150 dpi
  reports.tsv               doc_id, year, pages
  gate.txt                  50 doc ids (seed: FNV-1a of "house.scan@1")
  pilot.txt                 20 more, apart from the gate sample

Run from the repository root:  python scripts/house-scan-pages.py
Re-running skips pages already rendered.
"""
import glob
import os
import random
import sys

import pymupdf

ROOT = os.path.join("data", "officials", "house")
OUT = os.path.join("data", "officials", "house-scans")
DPI = 150
METHOD = "house.scan@1"


def fnv1a64(text: str) -> int:
    h = 0xCBF29CE484222325
    for b in text.encode("utf-8"):
        h ^= b
        h = (h * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return h


def main() -> int:
    paths = sorted(glob.glob(os.path.join(ROOT, "*", "[89]*.pdf")))
    if not paths:
        print("no scanned reports under", ROOT, file=sys.stderr)
        return 1
    rows = []
    for n, path in enumerate(paths, 1):
        doc_id = os.path.splitext(os.path.basename(path))[0]
        year = os.path.basename(os.path.dirname(path))
        folder = os.path.join(OUT, "pages", doc_id)
        os.makedirs(folder, exist_ok=True)
        with pymupdf.open(path) as doc:
            for i, page in enumerate(doc, 1):
                png = os.path.join(folder, f"p{i}.png")
                if not os.path.exists(png):
                    page.get_pixmap(dpi=DPI, colorspace=pymupdf.csGRAY).save(png)
            rows.append((doc_id, year, doc.page_count))
        if n % 200 == 0:
            print(f"{n}/{len(paths)} reports", flush=True)
    with open(os.path.join(OUT, "reports.tsv"), "w", encoding="utf-8", newline="\n") as f:
        f.write("doc_id\tyear\tpages\n")
        for r in rows:
            f.write(f"{r[0]}\t{r[1]}\t{r[2]}\n")
    ids = [r[0] for r in rows]
    rng = random.Random(fnv1a64(METHOD))
    drawn = rng.sample(ids, 70)
    for name, part in (("gate.txt", drawn[:50]), ("pilot.txt", drawn[50:])):
        with open(os.path.join(OUT, name), "w", encoding="utf-8", newline="\n") as f:
            f.write("\n".join(sorted(part)) + "\n")
    print(f"{len(rows)} reports, {sum(r[2] for r in rows)} pages; gate 50, pilot 20")
    return 0


if __name__ == "__main__":
    sys.exit(main())
