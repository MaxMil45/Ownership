import type { ModelWeights } from "./api";

function fixed(v: number | undefined, digits: number): string {
  return v === undefined || !Number.isFinite(v) ? "—" : v.toFixed(digits);
}

/** One line saying how a run's probabilities were calibrated (`model_method@1` Platt, `@2` isotonic). */
export function calibrationLine(w: ModelWeights): string {
  if (w.calibration === "isotonic") {
    const blocks = w.isotonic ?? [];
    const first = blocks[0];
    const last = blocks[blocks.length - 1];
    if (!first || !last) return "isotonic calibration: too few cases, probabilities uncalibrated";
    const raised = w.isotonic_raised ?? 0;
    const lo = first.prob;
    const hi = last.prob;
    return (
      `isotonic calibration: ${blocks.length} blocks, ${(lo * 100).toFixed(1)}% to ${(hi * 100).toFixed(1)}%` +
      (raised > 0 ? `, ${raised} raised to keep it non-decreasing` : "")
    );
  }
  return `Platt a=${fixed(w.platt_a, 3)}, b=${fixed(w.platt_b, 3)}`;
}
