import { useEffect, useState } from "react";
import { hashFor } from "./router";

export type WatchItem =
  | { kind: "company"; cik: number; name: string; ticker: string | null }
  | { kind: "investor"; id: string; name: string; sub?: string };

const KEY = "oe_watchlist_v1";
const EVENT = "oe-watchlist";
const MAX_ITEMS = 40;

export function watchKey(item: WatchItem): string {
  return item.kind === "company" ? `company:${item.cik}` : `investor:${item.id}`;
}

export function watchHref(item: WatchItem): string {
  return item.kind === "company"
    ? hashFor("/company", { cik: String(item.cik) })
    : hashFor("/lookup", { id: item.id, name: item.name });
}

export function parseWatchlist(raw: string | null): WatchItem[] {
  if (!raw) return [];
  try {
    const parsed = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    const out: WatchItem[] = [];
    const seen = new Set<string>();
    for (const x of parsed) {
      if (!x || typeof x !== "object") continue;
      if (x.kind === "company" && Number.isInteger(x.cik) && x.cik > 0 && typeof x.name === "string") {
        const item: WatchItem = {
          kind: "company",
          cik: x.cik,
          name: x.name,
          ticker: typeof x.ticker === "string" && x.ticker ? x.ticker : null,
        };
        const k = watchKey(item);
        if (!seen.has(k)) {
          seen.add(k);
          out.push(item);
        }
      } else if (x.kind === "investor" && typeof x.id === "string" && x.id && typeof x.name === "string") {
        const item: WatchItem = {
          kind: "investor",
          id: x.id,
          name: x.name,
          sub: typeof x.sub === "string" ? x.sub : undefined,
        };
        const k = watchKey(item);
        if (!seen.has(k)) {
          seen.add(k);
          out.push(item);
        }
      }
      if (out.length >= MAX_ITEMS) break;
    }
    return out;
  } catch {
    return [];
  }
}

export function loadWatchlist(): WatchItem[] {
  if (typeof localStorage === "undefined") return [];
  return parseWatchlist(localStorage.getItem(KEY));
}

export function saveWatchlist(items: WatchItem[]): void {
  if (typeof localStorage === "undefined") return;
  try {
    localStorage.setItem(KEY, JSON.stringify(items.slice(0, MAX_ITEMS)));
    window.dispatchEvent(new Event(EVENT));
  } catch {
    // Storage quota or private mode: ignore silently.
  }
}

export function toggleWatchItem(items: WatchItem[], item: WatchItem): WatchItem[] {
  const k = watchKey(item);
  if (items.some((x) => watchKey(x) === k)) {
    return items.filter((x) => watchKey(x) !== k);
  }
  return [item, ...items].slice(0, MAX_ITEMS);
}

export function useWatchlist() {
  const [items, setItems] = useState<WatchItem[]>(() => loadWatchlist());
  useEffect(() => {
    const sync = () => setItems(loadWatchlist());
    window.addEventListener(EVENT, sync);
    window.addEventListener("storage", sync);
    return () => {
      window.removeEventListener(EVENT, sync);
      window.removeEventListener("storage", sync);
    };
  }, []);
  const has = (item: WatchItem) => items.some((x) => watchKey(x) === watchKey(item));
  const toggle = (item: WatchItem) => {
    const next = toggleWatchItem(loadWatchlist(), item);
    saveWatchlist(next);
    setItems(next);
  };
  const remove = (item: WatchItem) => {
    const k = watchKey(item);
    const next = loadWatchlist().filter((x) => watchKey(x) !== k);
    saveWatchlist(next);
    setItems(next);
  };
  return { items, has, toggle, remove };
}
