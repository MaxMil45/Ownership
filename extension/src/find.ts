// Finds what looks like a person's name or a stock ticker in the text of a
// page. Pure functions (no DOM): tested on their own, and bundled into the
// content script by build.mjs, so this file only uses `export function` and
// `export const`.

export const MAX_NAMES = 300;
export const MAX_TICKERS = 100;

/** Words that often start a sentence or a headline; never the edge of a name. */
const EDGE_STOP = new Set(
  (
    "The A An In On At As And But Or For With By From To Of This That These Those It He She They We You I His Her Their Its Our " +
    "After Before While When Where Why How What Who Whom Which If Is Are Was Were Will Would Can Could Should May Might Must " +
    "Says Said Say Has Have Had Not No Yes So Then Than Also Now New More Most Some Any All Each Every Both Many Much Such " +
    "Monday Tuesday Wednesday Thursday Friday Saturday Sunday " +
    "January February March April June July August September October November December Jan Feb Mar Apr Jun Jul Aug Sep Sept Oct Nov Dec " +
    "Mr Mrs Ms Dr Sen Rep Hon President Chairman Chief Senator Representative Governor Secretary Judge Gen " +
    "Read Share Tweet Click Sign Subscribe Follow Photo Image Video Getty Reuters Associated Press Copyright Menu Home Search " +
    "Inc Corp Co Ltd LLC Plc"
  ).split(" "),
);

/** Two-word names that are places or institutions, not people. */
const PLACES = new Set(
  (
    "united states|new york|new jersey|new mexico|new hampshire|new zealand|new england|wall street|san francisco|los angeles|" +
    "san diego|san jose|las vegas|hong kong|south korea|north korea|south africa|saudi arabia|puerto rico|rhode island|" +
    "north carolina|south carolina|north dakota|south dakota|west virginia|silicon valley|white house|supreme court|" +
    "federal reserve|stock exchange|exchange commission|united kingdom|european union|middle east|east coast|west coast|" +
    "district columbia|capitol hill|state department|treasury department|justice department|labor department|" +
    "new york times|wall street journal|financial times|business insider|associated press"
  ).split("|"),
);

const PARTICLES = new Set(["de", "del", "della", "di", "da", "van", "von", "der", "den", "la", "le", "bin", "al", "el", "ten", "ter"]);
const SUFFIX = /^(?:Jr|Sr)\.?$|^(?:II|III|IV)$/;
/** `Smith`, `O'Brien`, `McDonald`, `Smith-Jones`, `MacArthur`: a capitalised name word. */
const CAP_WORD = /^(?:Mc|Mac|O['’]|D['’])?[A-Z][a-z]+(?:[-'’][A-Z]?[a-z]+)*$/;
const INITIAL = /^[A-Z]\.$/;

type Kind = "word" | "initial" | "particle" | "suffix";

function kindOf(tok: string): Kind | null {
  if (INITIAL.test(tok)) return "initial";
  if (SUFFIX.test(tok)) return "suffix";
  if (CAP_WORD.test(tok)) return "word";
  if (PARTICLES.has(tok)) return "particle";
  return null;
}

const TOKEN = /[\p{L}][\p{L}'’.-]*/gu;

interface Tok {
  text: string;
  kind: Kind | null;
  start: number;
  end: number;
}

/** The names in `text`, in order of first appearance, at most `MAX_NAMES`. */
export function findNames(text: string): string[] {
  const toks: Tok[] = [];
  for (const m of text.matchAll(TOKEN)) {
    let t = m[0];
    // A trailing period belongs to the word only for initials and suffixes.
    if (t.endsWith(".") && !INITIAL.test(t) && !SUFFIX.test(t)) t = t.replace(/\.+$/, "");
    t = t.replace(/[-'’]+$/, "");
    t = t.replace(/['’]s$/, "");
    toks.push({ text: t, kind: kindOf(t), start: m.index ?? 0, end: (m.index ?? 0) + m[0].length });
  }
  const seen = new Set<string>();
  const out: string[] = [];
  const add = (s: string): void => {
    if (!seen.has(s) && out.length < MAX_NAMES) {
      seen.add(s);
      out.push(s);
    }
  };
  let i = 0;
  while (i < toks.length) {
    // A run: name-like tokens separated by one space only.
    let j = i;
    while (
      j < toks.length &&
      toks[j]!.kind !== null &&
      (j === i || /^[  ]$/.test(text.slice(toks[j - 1]!.end, toks[j]!.start)))
    ) {
      j++;
    }
    if (j - i >= 2) windows(toks.slice(i, j), add);
    i = Math.max(j, i + 1);
  }
  return out;
}

function windows(run: Tok[], add: (s: string) => void): void {
  const n = run.length;
  // The whole run first (when short), then windows of 3 and 2 words.
  const sizes = n <= 4 ? [n, 3, 2] : [4, 3, 2];
  for (const size of sizes) {
    if (size > n || size < 2) continue;
    for (let a = 0; a + size <= n; a++) {
      const w = run.slice(a, a + size);
      if (acceptable(w)) add(w.map((t) => t.text).join(" "));
    }
  }
}

function acceptable(w: Tok[]): boolean {
  const first = w[0]!;
  const last = w[w.length - 1]!;
  if (first.kind === "particle" || first.kind === "suffix") return false;
  if (last.kind === "particle") return false;
  if (EDGE_STOP.has(first.text) || (EDGE_STOP.has(last.text) && last.kind !== "suffix")) return false;
  const words = w.filter((t) => t.kind === "word");
  if (words.length < 2) return false;
  // A suffix only at the end; particles only between words.
  for (let k = 0; k < w.length; k++) {
    if (w[k]!.kind === "suffix" && k !== w.length - 1) return false;
  }
  if (words.some((t) => EDGE_STOP.has(t.text) && t !== first && t !== last)) return false;
  const phrase = w
    .map((t) => t.text.toLowerCase())
    .join(" ")
    .replace(/[.]/g, "");
  if (PLACES.has(phrase)) return false;
  if (w.some((_, k) => k + 1 < w.length && PLACES.has(`${w[k]!.text} ${w[k + 1]!.text}`.toLowerCase()))) return false;
  return true;
}

const EXCHANGES = "NASDAQ|Nasdaq|NYSE American|NYSE|Nyse|AMEX|Amex|OTCQX|OTCQB|OTC|CBOE|TSX|TSXV|LSE";
/** Single-letter financial table units (`($M)`, `$B`, `$K`, `$T`) are never cashtags. */
const DOLLAR_UNIT_SKIP = new Set(["M", "B", "K", "T"]);

/**
 * Tickers written as `$TSLA` or `(NASDAQ: TSLA)` / `NYSE: BRK.B`. A bare
 * upper-case word is never taken for a ticker: too many other words look like
 * one. Single-letter financial units (`$M`, `$B`, `$K`, `$T`) are ignored
 * unless prefixed by an exchange name.
 */
export function findTickers(text: string): string[] {
  const out: string[] = [];
  const seen = new Set<string>();
  const re = new RegExp(`\\$([A-Z]{1,5}(?:\\.[A-Z])?)(?![A-Za-z0-9])|(?:${EXCHANGES})\\s*:\\s*([A-Z]{1,5}(?:\\.[A-Z])?)(?![A-Za-z0-9])`, "g");
  for (const m of text.matchAll(re)) {
    const t = (m[1] ?? m[2])!;
    if (m[1] !== undefined && DOLLAR_UNIT_SKIP.has(t)) continue;
    if (!seen.has(t) && out.length < MAX_TICKERS) {
      seen.add(t);
      out.push(t);
    }
  }
  return out;
}

export function findCandidates(text: string): { names: string[]; tickers: string[] } {
  return { names: findNames(text), tickers: findTickers(text) };
}

function escapeRegExp(s: string): string {
  return s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

/**
 * One regular expression that finds, in a piece of page text, every matched
 * name (longest first, so "Elon Musk" wins over a shorter name inside it)
 * and every matched ticker with its `$` or exchange prefix. The named group
 * `name` or `ticker` is the text to mark. `null` when there is nothing to find.
 */
export function markPattern(names: string[], tickers: string[]): RegExp | null {
  const parts: string[] = [];
  const sortedNames = [...names].sort((a, b) => b.length - a.length);
  for (const n of sortedNames) {
    parts.push(escapeRegExp(n).replace(/ /g, "[ \\u00a0]"));
  }
  const nameAlt = parts.length ? `(?<![\\p{L}'’-])(?<name>${parts.join("|")})(?:(?=['’]s(?![\\p{L}]))|(?![\\p{L}'’-]))` : null;
  const tk = [...tickers].sort((a, b) => b.length - a.length).map(escapeRegExp);
  const tickerAlt = tk.length
    ? `(?:\\$|(?:${EXCHANGES})\\s*:\\s*)(?<ticker>${tk.join("|")})(?![A-Za-z0-9])`
    : null;
  const alts = [nameAlt, tickerAlt].filter((s): s is string => s !== null);
  return alts.length ? new RegExp(alts.join("|"), "gu") : null;
}
