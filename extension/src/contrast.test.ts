// Text contrast (WCAG 2.2 AA, 4.5:1) of the extension's pages, light and dark,
// read from static/styles.css (the web app's src/contrast.test.ts does the same
// for the app). The card shown on other sites is checked in scan.ts's values.
import { describe, expect, it } from "vitest";
import css from "../static/styles.css?raw";

function tokens(block: string, base?: Map<string, string>): Map<string, string> {
  const out = new Map(base);
  for (const m of block.matchAll(/--([a-z0-9-]+):\s*(#[0-9a-f]{6})\b/gi)) if (m[1] && m[2]) out.set(m[1], m[2].toLowerCase());
  return out;
}
const darkAt = css.indexOf("@media (prefers-color-scheme: dark)");
const light = tokens(css.slice(0, darkAt));
const dark = tokens(css.slice(darkAt), light);
const get = (t: Map<string, string>, n: string) => {
  const v = t.get(n);
  if (!v) throw new Error(`--${n} missing`);
  return v;
};
const ch = (h: string) => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16));
const lum = (h: string) => {
  const [r = 0, g = 0, b = 0] = ch(h).map((v) => (v / 255 <= 0.03928 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};
const contrast = (a: string, b: string) => (Math.max(lum(a), lum(b)) + 0.05) / (Math.min(lum(a), lum(b)) + 0.05);
const wash = (h: string, to: number, a: number) => "#" + ch(h).map((v) => Math.round(v + (to - v) * a).toString(16).padStart(2, "0")).join("");

const TEXT = ["text", "text-2", "muted", "error", "s1-text", "s2-text", "s3-text", "s4-text", "s6-text"];

describe("extension text contrast", () => {
  for (const [name, t, to, a] of [["light", light, 0, 0.04], ["dark", dark, 255, 0.05]] as const) {
    it(`every text colour reaches 4.5:1 in the ${name} theme`, () => {
      const bgs = [get(t, "page"), get(t, "surface"), wash(get(t, "surface"), to, a)];
      const bad = TEXT.flatMap((x) => bgs.filter((b) => contrast(get(t, x), b) < 4.5).map((b) => `--${x} on ${b}: ${contrast(get(t, x), b).toFixed(2)}`));
      expect(bad).toEqual([]);
    });
  }

  it("every color: rule uses a text token", () => {
    const used = [...css.matchAll(/(?<![-\w])color:\s*([^;}]+)/g)].map((m) => (m[1] ?? "").trim());
    expect(used.length).toBeGreaterThan(10);
    const wrong = used.filter((v) => {
      if (v === "inherit" || v === "currentColor") return false;
      const token = /^var\(--([a-z0-9-]+)\)$/.exec(v)?.[1];
      return !token || !(TEXT.includes(token) || token === "page");
    });
    expect(wrong).toEqual([]);
  });

  it("the card on other sites: its text and button colours reach 4.5:1", () => {
    expect(contrast("#0b0b0b", "#fcfcfb")).toBeGreaterThanOrEqual(4.5);
    expect(contrast("#52514e", "#fcfcfb")).toBeGreaterThanOrEqual(4.5);
    expect(contrast("#f0efec", "#1a1a19")).toBeGreaterThanOrEqual(4.5);
    expect(contrast("#c3c2b7", "#1a1a19")).toBeGreaterThanOrEqual(4.5);
    expect(contrast("#ffffff", "#266cc1")).toBeGreaterThanOrEqual(4.5);
  });
});
