// What the page scanner (content script) and the background worker say to
// each other. Types only. The scanner never sees the token: the worker asks
// oe serve.

export type OpenTarget = { id: string; name?: string } | { name: string; key: string } | { cik: number };

/** One name or ticker on the page that has exactly one clear match. */
export interface PageHit {
  /** The text as found on the page (a name, or the ticker). */
  text: string;
  kind: "person" | "company";
  name: string;
  /** Who or what it is, in one line. */
  line: string;
  /** What they did last, if known. */
  last: string | null;
  note: string | null;
  open: OpenTarget;
}

export type ToBackground =
  | { type: "oe-match"; names: string[]; tickers: string[] }
  | { type: "oe-open"; open: OpenTarget };

export type MatchReply = { ok: true; hits: PageHit[] } | { ok: false; error: string };
