import { useEffect, useState, type ReactElement } from "react";
import { downloadInsiderCsv, getInsiderTrades, type InsiderTrade } from "../api";
import { count, money } from "../format";
import { displayName } from "../names";
import { hashFor, type Route } from "../router";
import {
  addScreen,
  cleanParams,
  EMPTY_PARAMS,
  loadScreens,
  paramsQuery,
  planWord,
  presetIsOn,
  priceText,
  pctText,
  queryParams,
  removeScreen,
  ROLE_CHOICES,
  roleList,
  sideWord,
  sortLabel,
  suspectWhy,
  storeScreens,
  toFilter,
  toggleRole,
  tradePresets,
  tradeRoleWords,
  type SavedScreen,
  type TradeParams,
} from "../insiderTradesText";
import { Loaded, ReceiptLink, Term } from "../ui";
import { useAsync } from "../useAsync";

const PAGE = 50;

/** Today in the browser's own calendar, `YYYY-MM-DD`. */
function today(): string {
  const d = new Date();
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

export function InsiderTrades({ route }: { route: Route }) {
  // The address holds the filters, so a screen can be bookmarked or shared.
  const applied = cleanParams(route.params);
  const page = Math.max(0, Number(route.params.page ?? "0") || 0);
  const [draft, setDraft] = useState<TradeParams>(applied);
  useEffect(() => setDraft(cleanParams(route.params)), [route.params]);
  const [screens, setScreens] = useState<SavedScreen[]>(() => loadScreens());
  const [screenName, setScreenName] = useState("");
  const [note, setNote] = useState<string | null>(null);

  const filter = toFilter(applied, page, PAGE);
  const state = useAsync((s) => getInsiderTrades(filter, s), [JSON.stringify(filter)]);

  const go = (p: TradeParams, pg: number) => {
    const params: Record<string, string | undefined> = { ...p, page: pg ? String(pg) : undefined };
    window.location.hash = hashFor("/insiders", params);
  };
  const set = (f: keyof TradeParams) => (e: { target: { value: string } }) =>
    setDraft((d) => ({ ...d, [f]: e.target.value }));
  const presets = tradePresets(today());
  const anySet = Object.values(applied).some(Boolean);
  const sort = applied.sort || "value";

  const save = () => {
    const next = addScreen(screens, screenName, applied);
    if (next === screens) return;
    setScreens(next);
    setNote(storeScreens(next) ? null : "This browser would not keep the saved screen (storage is blocked).");
    setScreenName("");
  };
  const drop = (name: string) => {
    const next = removeScreen(screens, name);
    setScreens(next);
    storeScreens(next);
  };
  const [downloading, setDownloading] = useState(false);
  const [csvError, setCsvError] = useState<string | null>(null);
  const download = () => {
    setDownloading(true);
    setCsvError(null);
    downloadInsiderCsv(filter)
      .catch((e: unknown) => setCsvError(e instanceof Error ? e.message : String(e)))
      .finally(() => setDownloading(false));
  };

  const header = (field: "value" | "filed" | "pct_change", label: string, num = true) => (
    <th className={num ? "num" : undefined} aria-sort={sort === field ? "descending" : "none"}>
      <button
        type="button"
        className="sort-head"
        onClick={() => go({ ...applied, sort: field === "value" ? "" : field }, 0)}
        title={`Sort by ${sortLabel(field)}`}
      >
        {label}
        {sort === field ? " ▼" : ""}
      </button>
    </th>
  );

  return (
    <>
      <div className="preset-bar" role="group" aria-label="Quick insider-trade screens">
        <button
          type="button"
          className={anySet ? "preset-chip" : "preset-chip on"}
          onClick={() => go(EMPTY_PARAMS, 0)}
          title="Every open-market trade made public in the last 30 days, largest first"
        >
          All trades
        </button>
        {presets.map((p) => (
          <button
            key={p.id}
            type="button"
            className={presetIsOn(p, applied) ? "preset-chip on" : "preset-chip"}
            title={p.note}
            onClick={() => go({ ...EMPTY_PARAMS, ...p.params }, 0)}
          >
            {p.label}
          </button>
        ))}
      </div>

      <form
        className="filters"
        onSubmit={(e) => {
          e.preventDefault();
          go(cleanParams({ ...draft }), 0);
        }}
      >
        <label>
          Trade
          <select value={draft.side} onChange={set("side")}>
            <option value="">Buys and sales</option>
            <option value="buy">Buys</option>
            <option value="sell">Sales</option>
          </select>
        </label>
        <label>
          Ticker
          <input value={draft.ticker} onChange={set("ticker")} size={8} placeholder="TSLA" />
        </label>
        <label>
          Min. dollars
          <input value={draft.min_value} onChange={set("min_value")} size={9} inputMode="numeric" placeholder="100000" />
        </label>
        <label>
          Max. dollars
          <input value={draft.max_value} onChange={set("max_value")} size={9} inputMode="numeric" />
        </label>
        <label>
          Public from
          <input type="date" value={draft.since} onChange={set("since")} />
        </label>
        <label>
          Public to
          <input type="date" value={draft.until} onChange={set("until")} />
        </label>
        <fieldset className="role-choices">
          <legend>Who (any of)</legend>
          {ROLE_CHOICES.map((r) => (
            <label key={r.id} className="check">
              <input
                type="checkbox"
                checked={roleList(draft.role).includes(r.id)}
                onChange={() => setDraft((d) => ({ ...d, role: toggleRole(d.role, r.id) }))}
              />
              {r.label}
            </label>
          ))}
        </fieldset>
        <label className="check">
          <input
            type="checkbox"
            checked={draft.exclude_plan === "1"}
            onChange={(e) => setDraft((d) => ({ ...d, exclude_plan: e.target.checked ? "1" : "" }))}
          />
          Leave out <Term id="plan">plan trades</Term>
        </label>
        <button className="primary" type="submit">
          Search
        </button>
        <button type="button" onClick={() => go(EMPTY_PARAMS, 0)}>
          Clear
        </button>
      </form>

      <div className="saved-screens">
        <span className="muted">Saved screens (kept in this browser):</span>
        {screens.length === 0 && <span className="muted"> none yet.</span>}
        {screens.map((s) => (
          <span key={s.name} className="saved-screen">
            <a href={hashFor("/insiders", Object.fromEntries(Object.entries(queryParams(s.query)).filter(([, v]) => v)))}>
              {s.name}
            </a>
            <button type="button" className="linkish" aria-label={`Remove saved screen ${s.name}`} onClick={() => drop(s.name)}>
              ×
            </button>
          </span>
        ))}
        <form
          className="inline-form"
          onSubmit={(e) => {
            e.preventDefault();
            save();
          }}
        >
          <input
            value={screenName}
            onChange={(e) => setScreenName(e.target.value)}
            maxLength={40}
            size={18}
            placeholder="Name this screen"
            aria-label="Name for the current filters"
          />
          <button type="submit" disabled={!screenName.trim()} title={paramsQuery(applied) || "no filters"}>
            Save screen
          </button>
        </form>
        {note && <span className="muted"> {note}</span>}
      </div>

      <Loaded state={state}>
        {(r) => (
          <div className="card">
            <div className="card-head">
              <div className="sub">
                {count(r.total)} trade{r.total === 1 ? "" : "s"} made public {applied.since ? "from" : "since"} {r.since}
                {applied.until ? ` to ${applied.until}` : ""} · largest value first unless you sort another way
              </div>
              <button type="button" onClick={download} disabled={downloading || r.total === 0}>
                {downloading ? "Preparing…" : r.total > 10000 ? "Download CSV (first 10,000)" : "Download CSV"}
              </button>
            </div>
            {csvError && <div className="error">{csvError}</div>}
            <TradeTable trades={r.trades} head={header} />
            <div className="pager">
              <button type="button" disabled={page === 0} onClick={() => go(applied, page - 1)}>
                Previous
              </button>
              <span className="muted" aria-live="polite">
                {r.total === 0 ? "0" : `${page * PAGE + 1}–${Math.min(r.total, page * PAGE + r.trades.length)}`} of{" "}
                {count(r.total)}
              </span>
              <button type="button" disabled={(page + 1) * PAGE >= r.total} onClick={() => go(applied, page + 1)}>
                Next
              </button>
            </div>
          </div>
        )}
      </Loaded>
    </>
  );
}

type HeadFn = (field: "value" | "filed" | "pct_change", label: string, num?: boolean) => ReactElement;

function TradeTable({ trades, head }: { trades: InsiderTrade[]; head: HeadFn }) {
  if (trades.length === 0) {
    return (
      <div className="empty">
        No open-market trades match. Widen the dates or loosen the dollar and role filters; the list reads Form 4 filings
        made public in the window.
      </div>
    );
  }
  return (
    <table className="insider-trades">
      <thead>
        <tr>
          {head("filed", "Filed", false)}
          <th>Company</th>
          <th>Insider</th>
          <th>Trade</th>
          <th className="num">Shares</th>
          <th className="num">Price</th>
          {head("value", "Value")}
          {head("pct_change", "% of holding")}
          <th>Filing</th>
        </tr>
      </thead>
      <tbody>
        {trades.map((t) => (
          <Row key={`${t.accession}-${t.owner_cik}-${t.code}`} t={t} />
        ))}
      </tbody>
    </table>
  );
}

function Row({ t }: { t: InsiderTrade }) {
  const plan = planWord(t.plan);
  const roles = tradeRoleWords(t);
  const insiderHref = t.investor_id
    ? hashFor("/lookup", { id: t.investor_id })
    : hashFor("/lookup", { name: t.owner_name, key: `cik:${t.owner_cik}` });
  const days = t.first_trade === t.last_trade ? t.first_trade : `${t.first_trade} to ${t.last_trade}`;
  return (
    <tr>
      <td title={t.receipt.filing_date_only ? "Filing date; the time of day is not known" : undefined}>{t.filed}</td>
      <td>
        <a href={hashFor("/company", { cik: String(t.issuer_cik) })}>
          {t.ticker ? <strong>{t.ticker}</strong> : null} {displayName(t.issuer_name)}
        </a>
      </td>
      <td>
        <a href={insiderHref}>{displayName(t.owner_name)}</a>
        {t.owners.length > 1 && (
          <span className="muted" title={t.owners.slice(1).map((o) => displayName(o.name)).join("; ")}>
            {" "}
            + {t.owners.length - 1} other{t.owners.length > 2 ? "s" : ""}
          </span>
        )}
        <div className="muted">{roles}</div>
      </td>
      <td className={t.code === "P" ? "buy-text" : "sell-text"} title={`Traded ${days}`}>
        {sideWord(t.code)}
        {plan === "plan" && (
          <>
            {" "}
            <span className="tag">
              <Term id="plan">plan</Term>
            </span>
          </>
        )}
        {t.suspect && (
          <>
            {" "}
            <span className="tag warn" title={suspectWhy(t.suspect_reason)}>
              <Term id="suspect">check filing</Term>
            </span>
          </>
        )}
        {t.amended && (
          <>
            {" "}
            <span className="tag" title="This row replaced one in an earlier filing">
              amended
            </span>
          </>
        )}
      </td>
      <td className="num">{count(Math.round(t.shares))}</td>
      <td className="num">{priceText(t.avg_price)}</td>
      <td className="num">{t.value === null ? "–" : money(t.value)}</td>
      <td className="num" title="Shares traded as a share of what the insider held before">
        {pctText(t.pct_change)}
      </td>
      <td>
        <ReceiptLink url={t.receipt.url} accession={t.accession}>
          {t.accession.slice(-12)}
        </ReceiptLink>
      </td>
    </tr>
  );
}
