import { describe, expect, it } from "vitest";
import { calibrationLine } from "./modelText";

const base = { intercept: 0, lambda: 1, features: [] };

describe("calibrationLine", () => {
  it("reads runs stored before model_method@2 as Platt", () => {
    expect(calibrationLine({ ...base, platt_a: 0.913, platt_b: 0.2779 })).toBe("Platt a=0.913, b=0.278");
  });

  it("describes isotonic blocks and the ones raised", () => {
    const w = {
      ...base,
      calibration: "isotonic" as const,
      isotonic_raised: 1,
      isotonic: [
        { mean_logit: -3, cases: 60, positives: 2, prob: 0.041 },
        { mean_logit: 4, cases: 900, positives: 880, prob: 0.977 },
      ],
    };
    expect(calibrationLine(w)).toBe("isotonic calibration: 2 blocks, 4.1% to 97.7%, 1 raised to keep it non-decreasing");
    expect(calibrationLine({ ...w, isotonic: [] })).toContain("uncalibrated");
  });
});
