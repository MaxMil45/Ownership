import { useEffect, useRef, useState, type ReactNode } from "react";
import { getSources, getStatus, loadSettings, SERVED } from "./api";
import { summarize } from "./healthText";
import { Company } from "./pages/Company";
import { FundCompare } from "./pages/FundCompare";
import { FundMoves } from "./pages/FundMoves";
import { Funds } from "./pages/Funds";
import { Fund } from "./pages/Fund";
import { Congress } from "./pages/Congress";
import { DataHealth } from "./pages/DataHealth";
import { Filing } from "./pages/Filing";
import { Events } from "./pages/Events";
import { InsiderTrades } from "./pages/InsiderTrades";
import { Guide } from "./pages/Guide";
import { History } from "./pages/History";
import { Lab } from "./pages/Lab";
import { Lookup } from "./pages/Lookup";
import { Models } from "./pages/Models";
import { Network } from "./pages/Network";
import { Overview } from "./pages/Overview";
import { Research } from "./pages/Research";
import { Review } from "./pages/Review";
import { Search } from "./pages/Search";
import { Settings } from "./pages/Settings";
import { Studies } from "./pages/Studies";
import { useRoute, type Route } from "./router";
import { SearchBox } from "./SearchBox";
import { Menu, PageHead } from "./ui";
import { useAsync } from "./useAsync";

const NAV: { path: string; label: string; also?: string[] }[] = [
  { path: "/", label: "Home" },
  { path: "/company", label: "Companies", also: ["/filing"] },
  { path: "/insiders", label: "Insiders" },
  { path: "/funds", label: "Funds", also: ["/funds/compare", "/funds/moves", "/fund"] },
  { path: "/congress", label: "Congress" },
  { path: "/events", label: "Events" },
];

/** Pages that work something out from the filings, rather than list them. */
const ANALYSIS_NAV = [
  { path: "/network", label: "Network", note: "Shared directors, holders and co-filers" },
  { path: "/history", label: "What happened after", note: "Returns after each kind of filing" },
  { path: "/studies", label: "Studies", note: "Questions tested on the past" },
  { path: "/research", label: "Prediction research", note: "What filings can and cannot predict" },
  { path: "/models", label: "Models", note: "Probability models and their checks" },
  { path: "/lab", label: "Strategy lab", note: "Your own rules, tested" },
];

const MORE_NAV = [
  { path: "/guide", label: "Guide" },
  { path: "/data", label: "Data health" },
  { path: "/review", label: "Review queue" },
  { path: "/settings", label: "Settings" },
];

/** A page about one company, person or fund: its own name is the title, not the page's. */
function isSubject(route: Route): boolean {
  const p = route.params;
  return (
    (route.path === "/company" && Number(p.cik) > 0) ||
    (route.path === "/lookup" && Boolean(p.name || p.id || p.key)) ||
    (route.path === "/fund" && Boolean(p.id))
  );
}

/** "16 Dec" from an ISO time. */
function shortDate(iso: string | null | undefined): string {
  if (!iso) return "?";
  return new Date(`${iso.slice(0, 10)}T00:00:00Z`).toLocaleDateString("en-GB", {
    day: "numeric",
    month: "short",
    timeZone: "UTC",
  });
}

/** Each page's title, what it shows, and the words to know for it. */
const HEADS: Record<string, { title: string; intro: ReactNode; terms?: string[] }> = {
  "/search": {
    title: "Search",
    intro: "Companies, members of Congress, and people or funds that appear in SEC filings, each listed apart.",
    terms: ["insider", "holder", "fund", "cik"],
  },
  "/lookup": {
    title: "Profile",
    intro: "Everything one filer has reported: roles, trades, stakes, and the filings behind them.",
    terms: ["insider", "open_market", "form4", "13d", "13f", "ptr"],
  },
  "/events": {
    title: "Events screener",
    intro:
      "Filings that matched one of the app's rules, newest first: cluster buys, planned sales, ended trading plans, new activist stakes, proxy fights, and 13F moves. Pick a preset or filter by kind, ticker, amount, or date.",
    terms: ["event", "cluster", "form144", "plan", "13d", "proxy", "known_on"],
  },
  "/insiders": {
    title: "Insider trades",
    intro:
      "Every open-market buy and sale that company insiders reported on Form 4, across all companies, whether or not a rule fired. Largest first by default; filter by who traded, how much, and whether a trading plan was behind it. This page only lists what was filed.",
    terms: ["open_market", "plan", "holding_change", "suspect", "insider", "form4", "known_on"],
  },
  "/company": {
    title: "Companies",
    intro:
      "A company's insiders, their buys and sales on the price chart, members of Congress who traded it, and its events. Then vs. now replays its insider filings as they stood on any past day.",
    terms: ["insider", "open_market", "form4", "13f", "npx", "ptr", "then_now", "lda", "obligation"],
  },
  "/network": {
    title: "Network & board interlocks",
    intro:
      "Who sits on whose board, who holds what, and who files together, one or two hops out, plus companies that share directors or officers. Every connection comes from a public SEC or House filing and links to it; people are joined only through the registry.",
    terms: ["interlock", "form4", "13f", "13d", "formd", "ptr"],
  },
  "/funds": {
    title: "Funds",
    intro:
      "Investment managers that file Form 13F, by name or by size, and the mutual funds and ETFs that report their holdings. Facts from the filings, not advice.",
    terms: ["13f", "fund", "nport"],
  },
  "/funds/compare": {
    title: "Compare quarters",
    intro:
      "One manager's stock holdings at two quarter ends side by side: what is new, closed, added to, trimmed or unchanged, as the 13F reports state it.",
    terms: ["13f", "position_change"],
  },
  "/funds/moves": {
    title: "Moves across managers",
    intro:
      "For one quarter against the one before: the companies the most 13F managers newly reported, added to, trimmed or closed. Counts and dollars from filings, not picks.",
    terms: ["13f", "position_change"],
  },
  "/fund": {
    title: "Fund",
    intro: "One mutual fund or ETF: the stock it held at its latest Form N-PORT report, and how it voted.",
    terms: ["nport", "npx"],
  },
  "/congress": {
    title: "Members of Congress",
    intro: "Stock trades House members reported for themselves, their spouse and children, newest first.",
    terms: ["ptr", "lda", "obligation"],
  },
  "/history": {
    title: "What happened after",
    intro:
      "How stocks did after each kind of filing, from the first close after it became public, against the S&P 500. Compare each row with the yardstick, not with zero. History, not advice.",
    terms: ["vs_market", "yardstick", "known_on"],
  },
  "/research": {
    title: "Research",
    intro:
      "Can filings alone predict what happens next? Each question was written down before it was tested, scored on years the models never saw, and is now waiting on new filings. The charts show how much each idea helped and how sure we can be.",
    terms: ["log_loss", "calibration", "known_on"],
  },
  "/studies": {
    title: "Studies",
    intro:
      "Questions asked of the past, written down before they were run: for example, did an insider's buy do better when the buyer was the chief executive? Each shows how many cases were measured, how sure the result is, and the filings behind every case. History, not advice.",
    terms: ["vs_market", "yardstick", "known_on", "receipt"],
  },
  "/models": {
    title: "Research models",
    intro:
      "Pre-registered calibrated probability models (ADR 0016): walk-forward skill over a simple baseline, single-look lockbox verification, and calibration reliability curves. What followed similar filings in the past; not a recommendation.",
    terms: ["known_on", "receipt"],
  },
  "/lab": {
    title: "Strategy lab",
    intro:
      "Your own playground: rules built on filings, tested on past years against random companies of the same size, then written down before the prices exist. A list here is a reading of evidence, not advice, and most rules show no edge.",
    terms: ["known_on", "yardstick"],
  },
  "/review": {
    title: "Review",
    intro:
      "Names the registry could not place on its own, each with the filing that shows it. Nothing is merged by guessing: you pick the right investor or rule one out, copy the line, and the next registry build applies it.",
    terms: ["cik"],
  },
  "/filing": {
    title: "Filing",
    intro:
      "One filing as this app holds it: when it became public, where the copy came from and its fingerprint, what it says, what amended it or what it amended (field by field), and the events that cite it.",
    terms: ["known_on", "then_now"],
  },
  "/data": {
    title: "Data health",
    intro:
      "How recent each source is, when it was loaded, what it covers, and whether the views built from it are up to date. Check here before relying on an answer: the app shows only what has been loaded.",
    terms: ["known_on", "13f"],
  },
  "/guide": {
    title: "Guide",
    intro: "How to use the app, what it can and cannot tell you, and every word it uses.",
  },
  "/settings": { title: "Settings", intro: "Where the app finds oe serve." },
};

export function App() {
  const route = useRoute();
  const [token, setToken] = useState(() => loadSettings().token);
  useEffect(() => {
    const on = () => setToken(loadSettings().token);
    window.addEventListener("oe-settings", on);
    return () => window.removeEventListener("oe-settings", on);
  }, []);

  // In development, without a token only Settings works.
  const needsToken = !SERVED && !token;
  const path = needsToken ? "/settings" : route.path;
  // Both calls failing means the server or its database is away: say so once and keep trying.
  const [attempt, setAttempt] = useState(0);
  const status = useAsync((s) => getStatus(s), [token, attempt]);
  const sources = useAsync((s) => getSources(s), [token, attempt]);
  const attention = sources.data ? summarize(sources.data).note : "";
  const down = Boolean(status.error && sources.error);
  const [wasDown, setWasDown] = useState(false);
  useEffect(() => {
    if (down) setWasDown(true);
    else if (status.data || sources.data) setWasDown(false);
  }, [down, status.data, sources.data]);
  useEffect(() => {
    if (!down) return;
    const t = setTimeout(() => setAttempt((n) => n + 1), 5000);
    return () => clearTimeout(t);
  }, [down, attempt]);
  const offline = (down || wasDown) && path !== "/settings" && path !== "/guide";
  const subject = isSubject(route) && !needsToken;
  const head = HEADS[path];
  const known = path === "/" || head !== undefined;
  useEffect(() => {
    document.title = head ? `${head.title} · Ownership Engine` : "Ownership Engine";
  }, [head, subject]);
  // A new page: move focus to its content, so keyboard and screen-reader users start there
  // (not on the first load, and not on the home page, whose search box takes focus itself).
  const main = useRef<HTMLElement>(null);
  const firstPath = useRef(true);
  useEffect(() => {
    if (firstPath.current) {
      firstPath.current = false;
      return;
    }
    if (path !== "/") main.current?.focus();
  }, [path]);
  return (
    <div className="app">
      <a
        className="skip-link"
        href="#main"
        onClick={(e) => {
          // The address holds the route, so focus the content instead of following the link.
          e.preventDefault();
          main.current?.focus();
        }}
      >
        Skip to content
      </a>
      <header className="topbar">
        <a className="brand" href="#/">
          Ownership Engine
        </a>
        <nav aria-label="Main">
          {NAV.map((n) => (
            <a key={n.path} href={`#${n.path}`} aria-current={path === n.path || n.also?.includes(path) ? "page" : undefined}>
              {n.label}
            </a>
          ))}
        </nav>
        <Menu label="Analysis" items={ANALYSIS_NAV} path={path} />
        {path !== "/" && path !== "/search" && <SearchBox />}
        <span className="right">
          <a
            href={status.error ? "#/settings" : "#/data"}
            className={attention ? "status attention" : "status"}
            title={
              status.error
                ? "Click for settings."
                : "The data this app shows stays on this computer. Click for data health."
            }
          >
            <span aria-hidden="true">{status.data ? (attention ? "▲ " : "● ") : status.error ? "○ " : ""}</span>
            {status.data
              ? `Data to ${shortDate(status.data.latest_accepted)}${attention ? ` · ${attention}` : ""}`
              : status.error
                ? "Not connected"
                : "Connecting…"}
          </a>
          <Menu label="More" items={MORE_NAV} path={path} />
        </span>
      </header>
      <main id="main" ref={main} tabIndex={-1}>
        {status.error && !offline && path !== "/settings" && <div className="error">{status.error}</div>}
        {needsToken && <div className="notice">Paste your token below to start.</div>}
        {head && !subject && !offline && <PageHead title={head.title} intro={head.intro} terms={head.terms} />}
        {offline ? (
          <Offline message={status.error ?? sources.error} retry={() => setAttempt((n) => n + 1)} />
        ) : (
          <>
            {path === "/" && <Overview />}
            {path === "/search" && <Search route={route} />}
            {path === "/events" && <Events route={route} />}
            {path === "/insiders" && <InsiderTrades route={route} />}
            {path === "/company" && <Company route={route} />}
            {path === "/network" && <Network route={route} />}
            {path === "/funds" && <Funds route={route} />}
            {path === "/funds/compare" && <FundCompare route={route} />}
            {path === "/funds/moves" && <FundMoves route={route} />}
            {path === "/fund" && <Fund route={route} />}
            {path === "/congress" && <Congress route={route} />}
            {path === "/lookup" && <Lookup route={route} />}
            {path === "/history" && <History />}
            {path === "/research" && <Research />}
            {path === "/studies" && <Studies route={route} />}
            {path === "/models" && <Models />}
            {path === "/lab" && <Lab route={route} />}
            {path === "/review" && <Review route={route} />}
            {path === "/data" && <DataHealth />}
            {path === "/filing" && <Filing route={route} />}
            {path === "/guide" && <Guide route={route} />}
            {path === "/settings" && <Settings />}
          </>
        )}
        {!known && <div className="notice">No such page.</div>}
      </main>
      <footer className="footer">
        From public SEC and House filings, read on this computer. Facts, not advice. <a href="#/guide">Guide</a>
      </footer>
    </div>
  );
}

/** One message for the whole page when nothing can be read. */
function Offline({ message, retry }: { message: string | null; retry: () => void }) {
  return (
    <div className="card offline" role="alert">
      <h1>The data can't be reached</h1>
      <p>{message ? `The app answered: ${message}.` : "Trying again now…"}</p>
      <p className="sub">
        If you just started the app, the database may still be waking up. This page tries again every few seconds and
        opens by itself. If it stays like this, check that Docker Desktop is running and start the app again with{" "}
        <code>scripts\start.ps1</code>.
      </p>
      <button type="button" className="primary" onClick={retry}>
        Try now
      </button>
    </div>
  );
}
