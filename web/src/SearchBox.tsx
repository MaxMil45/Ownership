import { useEffect, useId, useMemo, useRef, useState } from "react";
import { findCompanies, lookup } from "./api";
import { kindLabel } from "./describe";
import { hashFor, navigate } from "./router";

interface Suggestion {
  key: string;
  group: "Companies" | "Congress" | "Funds & people";
  title: string;
  badge?: string;
  meta: string;
  href: string;
  onPick: () => void;
}

/**
 * Command-style unified search for companies, tickers, insiders, funds, and
 * members of Congress. Typing shows live grouped suggestions; pressing `/` or
 * `Ctrl+K` focuses the box from anywhere outside an input.
 */
export function SearchBox({ initial = "", big = false }: { initial?: string; big?: boolean }) {
  const [q, setQ] = useState(initial);
  const [debounced, setDebounced] = useState("");
  const [open, setOpen] = useState(false);
  const [active, setActive] = useState(-1);
  const [items, setItems] = useState<Suggestion[]>([]);
  const [loading, setLoading] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);
  const wrapRef = useRef<HTMLDivElement>(null);
  const listId = useId();

  useEffect(() => setQ(initial), [initial]);

  // Global `/` and `Ctrl/Cmd+K` shortcut to focus search quickly.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      const inField =
        target && (target.tagName === "INPUT" || target.tagName === "TEXTAREA" || target.tagName === "SELECT" || target.isContentEditable);
      if ((e.key === "k" || e.key === "K") && (e.ctrlKey || e.metaKey)) {
        e.preventDefault();
        inputRef.current?.focus();
        inputRef.current?.select();
      } else if (e.key === "/" && !e.ctrlKey && !e.metaKey && !e.altKey && !inField) {
        e.preventDefault();
        inputRef.current?.focus();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // Close dropdown on outside click.
  useEffect(() => {
    const onDown = (e: MouseEvent) => {
      if (wrapRef.current && !wrapRef.current.contains(e.target as Node)) {
        setOpen(false);
      }
    };
    document.addEventListener("mousedown", onDown);
    return () => document.removeEventListener("mousedown", onDown);
  }, []);

  useEffect(() => {
    const v = q.trim();
    if (v.length < 2) {
      setDebounced("");
      setItems([]);
      setLoading(false);
      return;
    }
    const t = setTimeout(() => setDebounced(v), 180);
    return () => clearTimeout(t);
  }, [q]);

  useEffect(() => {
    if (!debounced) return;
    const ac = new AbortController();
    setLoading(true);
    Promise.all([
      findCompanies(debounced, ac.signal).catch(() => null),
      lookup(debounced, ac.signal).catch(() => null),
    ]).then(([co, pe]) => {
      if (ac.signal.aborted) return;
      const out: Suggestion[] = [];
      const upper = debounced.replace(/^\$/, "").toUpperCase();
      const companies = [...(co?.companies ?? [])].sort(
        (a, b) => Number(b.ticker === upper) - Number(a.ticker === upper),
      );
      for (const c of companies.slice(0, 5)) {
        out.push({
          key: `co:${c.cik}`,
          group: "Companies",
          title: c.name,
          badge: c.ticker ?? undefined,
          meta: c.former_name ? `formerly ${c.former_name} · CIK ${c.cik}` : `CIK ${c.cik}`,
          href: hashFor("/company", { cik: String(c.cik) }),
          onPick: () => navigate("/company", { cik: String(c.cik) }),
        });
      }
      const cands = pe?.result === "found" ? pe.candidates : [];
      const members = cands.filter((c) => c.official).slice(0, 3);
      for (const m of members) {
        const id = m.investor_id ?? m.key;
        out.push({
          key: `m:${id}`,
          group: "Congress",
          title: m.display_name,
          badge: "Congress",
          meta: `${m.filings} filing${m.filings === 1 ? "" : "s"}`,
          href: hashFor("/lookup", { id, name: debounced }),
          onPick: () => navigate("/lookup", { id, name: debounced }),
        });
      }
      const others = cands.filter((c) => !c.official).slice(0, 4);
      for (const p of others) {
        const id = p.investor_id ?? p.key;
        out.push({
          key: `p:${id}`,
          group: "Funds & people",
          title: p.display_name,
          badge: p.kinds[0] ? kindLabel(p.kinds[0]) : undefined,
          meta: `${p.filings} filing${p.filings === 1 ? "" : "s"}${p.last_on ? ` · last ${p.last_on.slice(0, 7)}` : ""}`,
          href: hashFor("/lookup", { id, name: debounced }),
          onPick: () => navigate("/lookup", { id, name: debounced }),
        });
      }
      setItems(out);
      setActive(-1);
      setLoading(false);
    });
    return () => ac.abort();
  }, [debounced]);

  const grouped = useMemo(() => {
    const groups: { name: Suggestion["group"]; rows: { item: Suggestion; idx: number }[] }[] = [];
    items.forEach((item, idx) => {
      let g = groups.find((x) => x.name === item.group);
      if (!g) {
        g = { name: item.group, rows: [] };
        groups.push(g);
      }
      g.rows.push({ item, idx });
    });
    return groups;
  }, [items]);

  const showMenu = open && q.trim().length >= 2 && (loading || items.length > 0);

  return (
    <div ref={wrapRef} className={big ? "search-wrap big" : "search-wrap"}>
      <form
        role="search"
        className={big ? "search big" : "search"}
        onSubmit={(e) => {
          e.preventDefault();
          if (active >= 0 && items[active]) {
            setOpen(false);
            items[active]!.onPick();
            return;
          }
          const v = q.trim();
          if (v) {
            setOpen(false);
            navigate("/search", { q: v });
          }
        }}
      >
        <input
          ref={inputRef}
          type="search"
          value={q}
          onChange={(e) => {
            setQ(e.target.value);
            setOpen(true);
          }}
          onFocus={() => setOpen(true)}
          onKeyDown={(e) => {
            if (!showMenu) return;
            if (e.key === "ArrowDown") {
              e.preventDefault();
              setActive((a) => (items.length ? (a + 1) % items.length : -1));
            } else if (e.key === "ArrowUp") {
              e.preventDefault();
              setActive((a) => (items.length ? (a <= 0 ? items.length - 1 : a - 1) : -1));
            } else if (e.key === "Escape") {
              setOpen(false);
              setActive(-1);
            }
          }}
          placeholder={
            big
              ? "Jump to any ticker, company, insider, fund, or member of Congress… ( / )"
              : "Search company, ticker, person… ( / )"
          }
          aria-label="Search people, funds, companies and tickers"
          aria-autocomplete="list"
          aria-controls={showMenu ? listId : undefined}
          aria-expanded={showMenu}
          autoFocus={big}
          maxLength={200}
        />
        {big && (
          <button className="primary" type="submit">
            Search
          </button>
        )}
      </form>
      {showMenu && (
        <div id={listId} role="listbox" className="search-menu">
          {loading && items.length === 0 && <div className="search-menu-note">Searching…</div>}
          {grouped.map((g) => (
            <div key={g.name} className="search-menu-group">
              <div className="search-menu-label">{g.name}</div>
              {g.rows.map(({ item, idx }) => (
                <a
                  key={item.key}
                  role="option"
                  aria-selected={idx === active}
                  className={idx === active ? "search-opt active" : "search-opt"}
                  href={item.href}
                  onMouseEnter={() => setActive(idx)}
                  onMouseDown={(e) => {
                    if (e.button !== 0) return;
                    e.preventDefault();
                    setOpen(false);
                    item.onPick();
                  }}
                >
                  <span className="search-opt-main">
                    {item.badge && <span className="ticker">{item.badge}</span>}
                    <span className="search-opt-title">{item.title}</span>
                  </span>
                  <span className="search-opt-meta">{item.meta}</span>
                </a>
              ))}
            </div>
          ))}
          <a
            className="search-opt search-opt-all"
            href={hashFor("/search", { q: q.trim() })}
            onMouseDown={(e) => {
              if (e.button !== 0) return;
              e.preventDefault();
              setOpen(false);
              navigate("/search", { q: q.trim() });
            }}
          >
            All results for “{q.trim()}” →
          </a>
        </div>
      )}
    </div>
  );
}
