// Text contrast (WCAG 2.2 AA: 4.5:1 for normal text) for every colour the
// stylesheet uses as text, in the light and the dark theme, on every surface
// text sits on. Colours are read from styles.css itself, so a changed token is
// checked without editing this file.
import { describe, expect, it } from "vitest";
import css from "./styles.css?raw";

type Theme = Map<string, string>;

function tokens(block: string, base?: Theme): Theme {
  const out: Theme = new Map(base);
  for (const m of block.matchAll(/--([a-z0-9-]+):\s*(#[0-9a-f]{6})\b/gi)) {
    if (m[1] && m[2]) out.set(m[1], m[2].toLowerCase());
  }
  return out;
}

const darkAt = css.indexOf("@media (prefers-color-scheme: dark)");
const darkEnd = css.indexOf("}", css.indexOf("}", darkAt) + 1);
const light = tokens(css.slice(0, darkAt));
const dark = tokens(css.slice(darkAt, darkEnd), light);

function get(theme: Theme, name: string): string {
  const v = theme.get(name);
  if (!v) throw new Error(`--${name} is not a #rrggbb colour in styles.css`);
  return v;
}

function channels(hex: string): [number, number, number] {
  const c = (i: number) => parseInt(hex.slice(i, i + 2), 16);
  return [c(1), c(3), c(5)];
}

function luminance(hex: string): number {
  const lin = (v: number) => {
    const s = v / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  };
  const [r, g, b] = channels(hex);
  return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
}

function contrast(a: string, b: string): number {
  const la = luminance(a);
  const lb = luminance(b);
  return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05);
}

/** `over` with a black or white layer of the given opacity on top (the wash). */
function under(over: string, ink: "black" | "white", alpha: number): string {
  const t = ink === "black" ? 0 : 255;
  return "#" + channels(over).map((v) => Math.round(v + (t - v) * alpha).toString(16).padStart(2, "0")).join("");
}

// Every token a `color:` rule may use. Series and buy/sell colours are for
// chart marks; text uses their -text form.
const TEXT = [
  "text-primary",
  "text-secondary",
  "text-muted",
  "error",
  "s1-text",
  "s2-text",
  "s3-text",
  "s4-text",
  "s6-text",
  "buy-text",
  "sell-text",
];

const THEMES: [string, Theme, string[]][] = [
  ["light", light, [get(light, "page"), get(light, "surface-1"), under(get(light, "surface-1"), "black", 0.04)]],
  ["dark", dark, [get(dark, "page"), get(dark, "surface-1"), under(get(dark, "surface-1"), "white", 0.05)]],
];

describe("text contrast", () => {
  it("measures the WCAG formula correctly", () => {
    expect(contrast("#000000", "#ffffff")).toBeCloseTo(21, 5);
    expect(contrast("#767676", "#ffffff")).toBeCloseTo(4.54, 2);
  });

  for (const [name, theme, surfaces] of THEMES) {
    it(`every text colour reaches 4.5:1 in the ${name} theme`, () => {
      const failures: string[] = [];
      for (const t of TEXT) {
        const colour = get(theme, t);
        for (const bg of surfaces) {
          const r = contrast(colour, bg);
          if (r < 4.5) failures.push(`--${t} ${colour} on ${bg}: ${r.toFixed(2)}:1`);
        }
      }
      expect(failures).toEqual([]);
    });
  }

  it("inverted text (page colour on the main text colour) reaches 4.5:1", () => {
    for (const [, theme] of THEMES) {
      expect(contrast(get(theme, "page"), get(theme, "text-primary"))).toBeGreaterThanOrEqual(4.5);
    }
  });

  it("every color: rule uses a text token, never a chart colour", () => {
    const used = [...css.matchAll(/(?<![-\w])color:\s*([^;}]+)/g)].map((m) => (m[1] ?? "").trim());
    expect(used.length).toBeGreaterThan(50);
    const wrong = used.filter((v) => {
      if (v === "inherit" || v === "currentColor" || v === "transparent") return false;
      const token = /^var\(--([a-z0-9-]+)\)$/.exec(v)?.[1];
      // The page colour is text only on the main text colour (inverted buttons).
      return !token || !(TEXT.includes(token) || token === "page");
    });
    expect(wrong).toEqual([]);
  });
});
