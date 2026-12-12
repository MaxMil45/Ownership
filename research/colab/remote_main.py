"""Runs on the Colab VM (sent by `research/colab/run.ps1` with `colab exec -f`).

Unpacks /content/oe_bundle.zip, checks GPU/CPU hardware, installs any missing ML
libraries (`lightgbm`, `xgboost`, `catboost`; PyTorch+CUDA & sklearn ship on Colab),
runs `python -m oe_research $OE_ARGS` with streamed output, and packs
/content/oe_out into /content/oe_out.zip for download.
"""

import os
import shlex
import shutil
import subprocess
import sys
import zipfile

ROOT = "/content/oe"
OUT = "/content/oe_out"

shutil.rmtree(ROOT, ignore_errors=True)
shutil.rmtree(OUT, ignore_errors=True)
os.makedirs(OUT, exist_ok=True)
with zipfile.ZipFile("/content/oe_bundle.zip") as z:
    z.extractall(ROOT)

need = []
for mod, pkg in (
    ("lightgbm", "lightgbm"),
    ("xgboost", "xgboost"),
    ("catboost", "catboost"),
    ("sklearn", "scikit-learn"),
    ("pandas", "pandas"),
    ("scipy", "scipy"),
):
    try:
        __import__(mod)
    except ImportError:
        need.append(pkg)
if need:
    print("colab: installing", " ".join(need), flush=True)
    subprocess.run([sys.executable, "-m", "pip", "install", "-q", *need], check=True)

gpu_desc = "none"
try:
    import torch
    if torch.cuda.is_available():
        props = torch.cuda.get_device_properties(0)
        gpu_desc = f"{props.name} ({props.total_memory / 1e9:.1f} GB VRAM, CUDA {torch.version.cuda})"
except Exception as exc:  # noqa: BLE001
    gpu_desc = f"unavailable ({exc})"

args = shlex.split(os.environ.get("OE_ARGS", ""))
args = [a.replace("{EXPORTS}", f"{ROOT}/exports").replace("{OUT}", OUT) for a in args]
print(f"colab: {os.cpu_count()} CPUs, GPU={gpu_desc}; running oe_research {' '.join(args)}", flush=True)
proc = subprocess.Popen(
    [sys.executable, "-u", "-m", "oe_research", *args],
    cwd=f"{ROOT}/research",
    stdout=subprocess.PIPE,
    stderr=subprocess.STDOUT,
    text=True,
)
for line in proc.stdout:
    print(line, end="", flush=True)
code = proc.wait()

with zipfile.ZipFile("/content/oe_out.zip", "w", zipfile.ZIP_DEFLATED) as z:
    for base, _, files in os.walk(OUT):
        for f in files:
            p = os.path.join(base, f)
            z.write(p, os.path.relpath(p, OUT))
print(f"colab: exit {code}; packed {OUT}", flush=True)
if code:
    raise SystemExit(code)
