import { useEffect, useRef, useState, type ReactNode, type RefObject } from "react";
import type { Async } from "./useAsync";
import { accessionFromUrl, safeUrl } from "./format";
import { TERM } from "./glossary";
import { hashFor } from "./router";

/** A link to an SEC or House Clerk page; anything else is shown as text. */
export function ExternalLink({ url, children }: { url: string; children: ReactNode }) {
  const href = safeUrl(url);
  if (!href) return <>{children}</>;
  return (
    <a href={href} target="_blank" rel="noopener noreferrer">
      {children}
    </a>
  );
}

/**
 * A receipt: opens the filing in the app (what it says, when it became public,
 * its amendments) with a small link to the same filing on sec.gov. Falls back
 * to the SEC link alone when the link names no accession.
 */
export function ReceiptLink({ url, accession, children }: { url: string; accession?: string; children: ReactNode }) {
  const acc = accession ?? accessionFromUrl(url);
  if (!acc) return <ExternalLink url={url}>{children}</ExternalLink>;
  const sec = safeUrl(url);
  return (
    <>
      <a href={hashFor("/filing", { accession: acc })} title="Open this filing in the app">
        {children}
      </a>
      {sec && (
        <>
          {" "}
          <a
            className="sec-link"
            href={sec}
            target="_blank"
            rel="noopener noreferrer"
            aria-label={`${acc} on sec.gov`}
            title="On sec.gov"
          >
            ↗
          </a>
        </>
      )}
    </>
  );
}

/** Shows the error or a loading note; renders `children` once there is data. */
export function Loaded<T>({
  state,
  children,
}: {
  state: Async<T>;
  children: (data: T) => ReactNode;
}) {
  if (state.error) return <div className="error">{state.error}</div>;
  if (!state.data) return <div className="muted">Loading…</div>;
  return <>{children(state.data)}</>;
}

/** A word from the glossary: dotted underline, hover note, link to the Guide. */
export function Term({ id, children }: { id: string; children?: ReactNode }) {
  const g = TERM[id];
  if (!g) return <>{children}</>;
  return (
    <a className="term" href={hashFor("/guide", { term: id })} title={g.short}>
      {children ?? g.term}
    </a>
  );
}

/** The title of a page, what it shows, and the words to know for it. */
export function PageHead({ title, intro, terms }: { title: string; intro: ReactNode; terms?: string[] }) {
  return (
    <div className="page-head">
      <h1>{title}</h1>
      <p className="intro">{intro}</p>
      {terms && terms.length > 0 && (
        <details className="terms">
          <summary>Words used here</summary>
          {terms.map((t, i) => (
            <span key={t}>
              {i > 0 && " · "}
              <Term id={t} />
            </span>
          ))}
        </details>
      )}
    </div>
  );
}

/** A dropdown in the header; closes on a choice, a click elsewhere or Escape. */
export function Menu({
  label,
  items,
  path,
}: {
  label: string;
  items: { path: string; label: string; note?: string }[];
  path: string;
}) {
  const ref = useRef<HTMLDetailsElement>(null);
  useEffect(() => {
    const close = () => {
      if (ref.current) ref.current.open = false;
    };
    const onDown = (e: MouseEvent) => {
      if (ref.current && !ref.current.contains(e.target as Node)) close();
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || !ref.current?.open) return;
      close();
      ref.current.querySelector("summary")?.focus();
    };
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, []);
  // Any change of page closes it, also one made with the keyboard or Back.
  useEffect(() => {
    if (ref.current) ref.current.open = false;
  }, [path]);
  const here = items.some((m) => m.path === path);
  return (
    <details className="more-menu" ref={ref}>
      <summary className={here ? "more-btn on" : "more-btn"}>{label} ▾</summary>
      <div className="more-panel">
        {items.map((m) => (
          <a
            key={m.path}
            href={`#${m.path}`}
            aria-current={path === m.path ? "page" : undefined}
            onClick={() => {
              if (ref.current) ref.current.open = false;
            }}
          >
            {m.label}
            {m.note && <span className="more-note">{m.note}</span>}
          </a>
        ))}
      </div>
    </details>
  );
}

/**
 * The first `n` rows of a long list, and the button that shows the rest.
 * Call it before any early return (it holds state).
 */
export function useCapped<T>(rows: T[], n: number, noun: string): { shown: T[]; more: ReactNode } {
  const [all, setAll] = useState(false);
  if (rows.length <= n) return { shown: rows, more: null };
  return {
    shown: all ? rows : rows.slice(0, n),
    more: (
      <button type="button" className="show-more" aria-expanded={all} onClick={() => setAll(!all)}>
        {all ? `Show the first ${n} only` : `Show all ${rows.length} ${noun}`}
      </button>
    ),
  };
}

/** Links to the sections (`h2`) now on the page under `root`; cards that load later are added. */
export function OnThisPage({ root }: { root: RefObject<HTMLElement | null> }) {
  const [titles, setTitles] = useState<string[]>([]);
  const headings = () =>
    root.current ? [...root.current.querySelectorAll<HTMLElement>("h2:not([data-skip])")] : [];
  useEffect(() => {
    if (!root.current) return;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const read = () => {
      const next = headings().map((h) => (h.textContent ?? "").replace(/\s*\([^)]*\)/g, "").trim());
      setTitles((old) => (old.join("|") === next.join("|") ? old : next));
    };
    read();
    const seen = new MutationObserver(() => {
      clearTimeout(timer);
      timer = setTimeout(read, 120);
    });
    seen.observe(root.current, { childList: true, subtree: true });
    return () => {
      clearTimeout(timer);
      seen.disconnect();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [root]);
  if (titles.length < 3) return null;
  return (
    <nav className="on-this-page" aria-label="On this page">
      <span className="micro-label">On this page</span>
      {titles.map((t, i) => (
        <button key={`${t}-${i}`} type="button" onClick={() => headings()[i]?.scrollIntoView({ block: "start" })}>
          {t}
        </button>
      ))}
    </nav>
  );
}
