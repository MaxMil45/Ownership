// Right-click "Look up" on selected text, `oe <name>` in the address bar,
// and the answers for the page scanner. Nothing here reads the pages you
// visit: the scanner runs only when you click "Find on this page" (or on a
// site you added), and sends only candidate names to oe serve on this
// computer.

import { appLogin, match } from "./api.js";
import type { MatchReply, OpenTarget, ToBackground } from "./messages.js";
import { appPath, cleanQuery, hitsFromMatch } from "./text.js";

const MENU = "oe-lookup";
const MAX_LIST = 300;

function openResults(raw: string): void {
  const q = cleanQuery(raw);
  if (!q) return;
  void chrome.tabs.create({ url: chrome.runtime.getURL(`results.html?q=${encodeURIComponent(q)}`) });
}

chrome.runtime.onInstalled.addListener(() => {
  void chrome.contextMenus.removeAll().then(() =>
    chrome.contextMenus.create({ id: MENU, title: "Look up “%s” in Ownership Engine", contexts: ["selection"] }),
  );
});

chrome.contextMenus.onClicked.addListener((info) => {
  if (info.menuItemId === MENU && info.selectionText) openResults(info.selectionText);
});

chrome.omnibox.setDefaultSuggestion({ description: "Look up a person, fund, company or ticker in Ownership Engine" });
chrome.omnibox.onInputEntered.addListener(openResults);

const isStringList = (v: unknown): v is string[] =>
  Array.isArray(v) && v.length <= MAX_LIST && v.every((s) => typeof s === "string" && s.length <= 200);

function validOpen(o: unknown): o is OpenTarget {
  if (!o || typeof o !== "object") return false;
  const r = o as Record<string, unknown>;
  if (typeof r.cik === "number") return Number.isInteger(r.cik) && r.cik > 0;
  if (typeof r.id === "string") return r.id.length <= 300;
  return typeof r.name === "string" && typeof r.key === "string" && r.name.length <= 300 && r.key.length <= 300;
}

async function onMessage(msg: unknown): Promise<MatchReply | { ok: true } | { ok: false; error: string }> {
  const m = msg as Partial<ToBackground> | null;
  if (m && m.type === "oe-match") {
    if (!isStringList(m.names) || !isStringList(m.tickers)) return { ok: false, error: "bad request" };
    if (m.names.length === 0 && m.tickers.length === 0) return { ok: true, hits: [] };
    try {
      return { ok: true, hits: hitsFromMatch(await match(m.names, m.tickers)) };
    } catch (e) {
      return { ok: false, error: e instanceof Error ? e.message : String(e) };
    }
  }
  if (m && m.type === "oe-open" && validOpen(m.open)) {
    try {
      const login = await appLogin();
      await chrome.tabs.create({ url: appPath(login, m.open) });
      return { ok: true };
    } catch (e) {
      return { ok: false, error: e instanceof Error ? e.message : String(e) };
    }
  }
  return { ok: false, error: "unknown message" };
}

chrome.runtime.onMessage.addListener((msg, sender, sendResponse) => {
  // Only this extension's own scripts (never a web page) are answered.
  if (sender.id !== chrome.runtime.id) return false;
  void onMessage(msg).then(sendResponse);
  return true;
});
