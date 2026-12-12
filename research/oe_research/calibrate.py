"""Isotonic calibration of `model_method@2` §2, as `oe_model::IsotonicCalibrator`."""

from __future__ import annotations

from dataclasses import dataclass, field

import numpy as np

ISOTONIC_MIN_CASES = 200


def _sigmoid(z):
    z = np.asarray(z, dtype=np.float64)
    return np.where(z >= 0, 1.0 / (1.0 + np.exp(-np.abs(z))), np.exp(-np.abs(z)) / (1.0 + np.exp(-np.abs(z))))


@dataclass
class Isotonic:
    mean_logit: np.ndarray = field(default_factory=lambda: np.empty(0))
    prob: np.ndarray = field(default_factory=lambda: np.empty(0))
    cases: np.ndarray = field(default_factory=lambda: np.empty(0, dtype=np.int64))

    @classmethod
    def fit(cls, raw, y) -> "Isotonic":
        raw = np.asarray(raw, dtype=np.float64)
        y = np.asarray(y, dtype=bool)
        n = len(raw)
        pos = int(y.sum())
        if n < ISOTONIC_MIN_CASES or pos == 0 or pos == n:
            return cls()
        order = np.argsort(raw, kind="stable")
        zs, ys = raw[order], y[order]
        # tie groups of the raw score
        starts = np.r_[0, np.flatnonzero(np.diff(zs) != 0) + 1]
        ends = np.r_[starts[1:], n]
        stack: list[list] = []  # [sum_z, cases, positives]
        for s, e in zip(starts, ends):
            stack.append([float(zs[s:e].sum()), int(e - s), int(ys[s:e].sum())])
            while len(stack) >= 2:
                a, b = stack[-2], stack[-1]
                if a[2] * b[1] >= b[2] * a[1]:
                    stack.pop()
                    stack[-1] = [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
                else:
                    break
        min_cases = max(n // 100, 50)
        merged: list[list] = []
        acc = None
        for g in stack:
            a = g if acc is None else [acc[0] + g[0], acc[1] + g[1], acc[2] + g[2]]
            if a[1] >= min_cases:
                merged.append(a)
                acc = None
            else:
                acc = a
        if acc is not None:
            if merged:
                l = merged[-1]
                merged[-1] = [l[0] + acc[0], l[1] + acc[1], l[2] + acc[2]]
            else:
                merged.append(acc)
        probs, means, cases = [], [], []
        for sz, c, p in merged:
            pr = (p + 0.5) / (c + 1.0)
            if probs and pr < probs[-1]:
                pr = probs[-1]
            probs.append(pr)
            means.append(sz / c)
            cases.append(c)
        return cls(np.array(means), np.array(probs), np.array(cases, dtype=np.int64))

    def apply(self, raw) -> np.ndarray:
        raw = np.asarray(raw, dtype=np.float64)
        if len(self.mean_logit) == 0:
            return _sigmoid(raw)
        # np.interp is flat beyond the ends and linear between block means, as in Rust.
        return np.interp(raw, self.mean_logit, self.prob)
