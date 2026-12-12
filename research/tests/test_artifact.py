"""Unit tests for `oe.tree_ensemble.v1` serialization, checksum verification, and freezing."""

from __future__ import annotations

from pathlib import Path

import pytest

from oe_research.artifact import SCHEMA_VERSION, decode_artifact, freeze_from_round2_export
from oe_research.data import load_round2_export
from tests.test_headroom import _write_r2_export


def test_parity_fixture_checksum_and_schema():
    fix = Path(__file__).resolve().parents[2] / "crates" / "oe-model" / "tests" / "fixtures" / "tree_parity_v1.artifact"
    text = fix.read_text(encoding="utf-8")
    payload, digest = decode_artifact(text)
    assert payload["schema"] == SCHEMA_VERSION
    assert payload["model_id"] == "fixture.parity@1"
    assert len(digest) == 64

    with pytest.raises(ValueError, match="checksum mismatch"):
        decode_artifact(text.replace("fixture.parity@1", "fixture.parity@2"))


def test_freeze_from_round2_export_respects_purge_cutoff(tmp_path):
    d = _write_r2_export(tmp_path / "exp", n=3000, lockbox_start="2024-01-01")
    ex = load_round2_export(d)
    out = tmp_path / "frozen.artifact"
    info = freeze_from_round2_export(
        ex,
        model_id="insider.next_buyer@2",
        spec_sha256="a" * 64,
        full_arm_name="r2_filings",
        lockbox_start="2024-01-01",
        lockbox_end="2024-12-31",
        out_path=out,
        n_blocks=4,
    )
    assert out.exists()
    assert info["trained_through"] <= "2023-11-01"
    payload, digest = decode_artifact(out.read_text(encoding="utf-8"))
    assert digest == info["sha256"]
    assert payload["full_arm"]["feature_names"] == ["base_f", "r1_own", "item_202_earnings_30d"]
    assert len(payload["full_arm"]["members"]) == 4
