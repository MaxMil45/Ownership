// The page scanner (a content script). It runs only when you click "Find on
// this page" in the popup, or on a site you added in the options. It reads
// the visible text of the page, finds candidate names and tickers (in the
// browser, see find.ts), asks the background worker which of them have
// exactly one clear match, and underlines those. A card with who they are
// shows on hover or keyboard focus. The text of the page goes nowhere; only
// the candidate words go to oe serve on this computer, through the worker.
//
// Everything is built with DOM calls and textContent, never as HTML. The
// card lives in a closed shadow root so the page cannot read or restyle it.

import { findCandidates, markPattern } from "./find.js";
import type { MatchReply, PageHit, ToBackground } from "./messages.js";

interface State {
  on: boolean;
  busy: boolean;
  marks: HTMLElement[];
  host: HTMLElement | null;
  clear: () => void;
}

const KEY = "__oeScanState";
const MAX_TEXT = 1_500_000;
const MAX_MARKS = 300;
const SKIP_SELECTOR = "script,style,noscript,textarea,input,select,option,iframe,svg,canvas,a,button,[data-oe-mark]";
const g = globalThis as unknown as Record<string, State | undefined>;

function textNodes(): Text[] {
  if (!document.body) return [];
  const out: Text[] = [];
  let size = 0;
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT, {
    acceptNode(n) {
      const p = n.parentElement;
      if (!p || p.isContentEditable || p.closest(SKIP_SELECTOR)) return NodeFilter.FILTER_REJECT;
      return n.nodeValue && n.nodeValue.trim().length > 1 ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_REJECT;
    },
  });
  for (let n = walker.nextNode(); n && size < MAX_TEXT; n = walker.nextNode()) {
    out.push(n as Text);
    size += (n.nodeValue ?? "").length;
  }
  return out;
}

function ask(msg: ToBackground): Promise<MatchReply | { ok: boolean; error?: string }> {
  return chrome.runtime.sendMessage(msg).catch((e: unknown) => ({ ok: false, error: String(e) }));
}

// ---- the card --------------------------------------------------------------

const CSS = `
:host { all: initial; }
.card, .toast { position: fixed; z-index: 2147483647; font: 13px/1.4 system-ui, sans-serif; color: #0b0b0b;
  background: #fcfcfb; border: 1px solid rgba(11,11,11,.2); border-radius: 8px; box-shadow: 0 4px 18px rgba(0,0,0,.25); }
.card { max-width: 320px; padding: 10px 12px; }
.card[hidden], .toast[hidden] { display: none; }
.name { font-weight: 650; font-size: 14px; }
.line { margin-top: 2px; }
.last, .note, .warn { margin-top: 4px; color: #52514e; font-size: 12px; }
.warn { font-style: italic; }
button { margin-top: 8px; font: inherit; padding: 4px 10px; border-radius: 6px; border: 1px solid #266cc1;
  background: #266cc1; color: #fff; cursor: pointer; } /* white on it: 5.3:1 (#2a78d6 was 4.4:1) */
button:focus-visible { outline: 3px solid #eda100; outline-offset: 2px; }
.toast { right: 16px; bottom: 16px; padding: 8px 12px; max-width: 300px; }
@media (prefers-color-scheme: dark) {
  .card, .toast { color: #f0efec; background: #1a1a19; border-color: rgba(255,255,255,.2); }
  .last, .note, .warn { color: #c3c2b7; }
}
`;

interface Ui {
  host: HTMLElement;
  card: HTMLElement;
  toast: HTMLElement;
  toastTimer: number | undefined;
  hideTimer: number | undefined;
  current: HTMLElement | null;
}

function makeUi(): Ui {
  const host = document.createElement("div");
  host.setAttribute("data-oe-mark", "host");
  const root = host.attachShadow({ mode: "closed" });
  try {
    const sheet = new CSSStyleSheet();
    sheet.replaceSync(CSS);
    root.adoptedStyleSheets = [sheet];
  } catch {
    // Without constructable style sheets the card still works, just unstyled.
  }
  const card = document.createElement("div");
  card.className = "card";
  card.id = "oe-card";
  card.setAttribute("role", "tooltip");
  card.hidden = true;
  const toast = document.createElement("div");
  toast.className = "toast";
  toast.setAttribute("role", "status");
  toast.hidden = true;
  root.append(card, toast);
  document.documentElement.append(host);
  return { host, card, toast, toastTimer: undefined, hideTimer: undefined, current: null };
}

function say(ui: Ui, text: string): void {
  ui.toast.textContent = `Ownership Engine: ${text}`;
  ui.toast.hidden = false;
  window.clearTimeout(ui.toastTimer);
  ui.toastTimer = window.setTimeout(() => {
    ui.toast.hidden = true;
  }, 6000);
}

function div(cls: string, text: string): HTMLElement {
  const d = document.createElement("div");
  d.className = cls;
  d.textContent = text;
  return d;
}

function showCard(ui: Ui, mark: HTMLElement, hit: PageHit): void {
  window.clearTimeout(ui.hideTimer);
  ui.card.textContent = "";
  ui.card.append(div("name", hit.name), div("line", hit.line));
  if (hit.last) ui.card.append(div("last", hit.last));
  if (hit.note) ui.card.append(div("note", hit.note));
  if (hit.kind === "person") {
    ui.card.append(div("warn", "The name matches a filer in the SEC data. Check it is the same person."));
  }
  const open = document.createElement("button");
  open.type = "button";
  open.textContent = hit.kind === "person" ? "Open profile" : "Open company";
  open.addEventListener("click", () => {
    void ask({ type: "oe-open", open: hit.open }).then((r) => {
      if (!r.ok) say(ui, r.error ?? "could not open the app");
    });
  });
  ui.card.append(open);
  ui.card.hidden = false;
  const r = mark.getBoundingClientRect();
  const w = ui.card.offsetWidth || 300;
  const left = Math.max(8, Math.min(r.left, window.innerWidth - w - 8));
  const below = r.bottom + 6;
  const top = below + ui.card.offsetHeight > window.innerHeight - 8 ? Math.max(8, r.top - ui.card.offsetHeight - 6) : below;
  ui.card.style.left = `${left}px`;
  ui.card.style.top = `${top}px`;
  ui.current = mark;
  mark.setAttribute("aria-describedby", "oe-card");
}

function hideCard(ui: Ui, soon: boolean): void {
  window.clearTimeout(ui.hideTimer);
  const hide = (): void => {
    ui.card.hidden = true;
    ui.current?.removeAttribute("aria-describedby");
    ui.current = null;
  };
  if (soon) ui.hideTimer = window.setTimeout(hide, 250);
  else hide();
}

// ---- marking ---------------------------------------------------------------

function style(el: HTMLElement): void {
  el.style.setProperty("border-bottom", "2px dotted #2a78d6");
  el.style.setProperty("background", "rgba(42,120,214,.14)");
  el.style.setProperty("color", "inherit");
  el.style.setProperty("cursor", "help");
  el.style.setProperty("padding", "0");
}

const norm = (s: string): string => s.replace(/\s+/g, " ").trim();

function markNode(node: Text, re: RegExp, byText: Map<string, PageHit>, byTicker: Map<string, PageHit>, ui: Ui, state: State): void {
  if (!node.isConnected) return;
  const text = node.nodeValue ?? "";
  re.lastIndex = 0;
  let last = 0;
  let frag: DocumentFragment | null = null;
  for (let m = re.exec(text); m; m = re.exec(text)) {
    if (state.marks.length >= MAX_MARKS) break;
    const nameHit = m.groups?.name !== undefined ? byText.get(norm(m.groups.name)) : undefined;
    const tickerHit = m.groups?.ticker !== undefined ? byTicker.get(m.groups.ticker) : undefined;
    const hit = nameHit ?? tickerHit;
    const shown = m.groups?.name ?? m.groups?.ticker;
    if (!hit || shown === undefined) continue;
    const start = m.groups?.name !== undefined ? m.index : m.index + m[0].length - shown.length;
    frag ??= document.createDocumentFragment();
    frag.append(text.slice(last, start));
    const mark = document.createElement("mark");
    mark.className = "oe-hit";
    mark.setAttribute("data-oe-mark", "hit");
    mark.tabIndex = 0;
    mark.textContent = shown;
    style(mark);
    mark.addEventListener("mouseenter", () => showCard(ui, mark, hit));
    mark.addEventListener("focus", () => showCard(ui, mark, hit));
    mark.addEventListener("mouseleave", () => hideCard(ui, true));
    mark.addEventListener("blur", () => hideCard(ui, true));
    mark.addEventListener("keydown", (e) => {
      if (e.key === "Escape") hideCard(ui, false);
      if (e.key === "Enter" || e.key === " ") {
        e.preventDefault();
        showCard(ui, mark, hit);
        ui.card.querySelector("button")?.focus();
      }
    });
    state.marks.push(mark);
    frag.append(mark);
    last = start + shown.length;
  }
  if (frag) {
    frag.append(text.slice(last));
    node.replaceWith(frag);
  }
}

async function scan(state: State): Promise<void> {
  const ui = makeUi();
  state.host = ui.host;
  ui.card.addEventListener("mouseenter", () => window.clearTimeout(ui.hideTimer));
  ui.card.addEventListener("mouseleave", () => hideCard(ui, true));
  ui.card.addEventListener("focusin", () => window.clearTimeout(ui.hideTimer));
  ui.card.addEventListener("focusout", () => hideCard(ui, true));
  const onDocKeydown = (e: KeyboardEvent): void => {
    if (e.key === "Escape") hideCard(ui, false);
  };
  document.addEventListener("keydown", onDocKeydown);
  state.clear = () => {
    window.clearTimeout(ui.toastTimer);
    window.clearTimeout(ui.hideTimer);
    document.removeEventListener("keydown", onDocKeydown);
    for (const m of state.marks) {
      const parent = m.parentNode;
      m.replaceWith(document.createTextNode(m.textContent ?? ""));
      parent?.normalize();
    }
    state.marks = [];
    ui.host.remove();
    state.on = false;
  };

  const nodes = textNodes();
  const cand = findCandidates(nodes.map((n) => n.nodeValue ?? "").join("\n"));
  if (cand.names.length === 0 && cand.tickers.length === 0) {
    say(ui, "no names or tickers found on this page.");
    state.on = false;
    return;
  }
  const reply = await ask({ type: "oe-match", names: cand.names, tickers: cand.tickers });
  if (!reply.ok || !("hits" in reply)) {
    say(ui, ("error" in reply && reply.error) || "could not ask oe serve.");
    state.on = false;
    return;
  }
  const byText = new Map<string, PageHit>();
  const byTicker = new Map<string, PageHit>();
  for (const h of reply.hits) (h.kind === "company" ? byTicker : byText).set(norm(h.text), h);
  const re = markPattern([...byText.keys()], [...byTicker.keys()]);
  if (re) for (const n of nodes) markNode(n, re, byText, byTicker, ui, state);
  const people = state.marks.filter((m) => byText.has(norm(m.textContent ?? ""))).length;
  say(
    ui,
    state.marks.length === 0
      ? "nothing on this page has a clear match."
      : `${state.marks.length} underlined (${people} names, ${state.marks.length - people} tickers). Hover or Tab to a mark.`,
  );
}

const existing = g[KEY];
if (existing) {
  // A second click: take the marks away, or put them back.
  if (existing.busy) {
    // still working
  } else if (existing.on) {
    existing.clear();
  } else {
    existing.on = true;
    existing.busy = true;
    void scan(existing).finally(() => {
      existing.busy = false;
    });
  }
} else {
  const state: State = { on: true, busy: true, marks: [], host: null, clear: () => undefined };
  g[KEY] = state;
  void scan(state).finally(() => {
    state.busy = false;
  });
}
