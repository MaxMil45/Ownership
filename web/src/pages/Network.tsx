import { useEffect, useMemo, useState } from "react";
import {
  findCompanies,
  getNetwork,
  getNetworkLeaders,
  lookup,
  type NetworkEdge,
  type NetworkGraph as NetworkData,
  type NetworkNode,
} from "../api";
import { BoardInterlocksCard } from "../BoardInterlocks";
import { count } from "../format";
import { NetworkGraph } from "../NetworkGraph";
import {
  ALL_EDGE_GROUPS,
  EDGE_GROUPS,
  edgeGroupCounts,
  edgeGroupMeta,
  edgeKindLabel,
  filterNetwork,
  networkSummary,
  NODE_KIND_META,
  nodeDisplayName,
  nodeKindLabel,
  nodeNetworkHref,
  nodePageHref,
  type EdgeGroup,
} from "../networkLayout";
import { hashFor, navigate, type Route } from "../router";
import { ExternalLink, Loaded, ReceiptLink, Term } from "../ui";
import { useAsync } from "../useAsync";
import { WatchButton } from "../WatchButton";
import { useWatchlist } from "../watchlist";

function NetworkPicker() {
  const [q, setQ] = useState("");
  const [typed, setTyped] = useState("");
  const watchlist = useWatchlist();
  useEffect(() => {
    const t = setTimeout(() => setTyped(q.trim()), 250);
    return () => clearTimeout(t);
  }, [q]);

  const results = useAsync(
    async (signal) => {
      if (typed.length < 2) return null;
      const [cos, inv] = await Promise.all([
        findCompanies(typed, signal).catch(() => ({ companies: [] })),
        lookup(typed, signal).catch(() => ({ result: "found" as const, message: "", candidates: [] })),
      ]);
      return {
        companies: cos.companies.slice(0, 8),
        people: inv.result === "found" ? inv.candidates.slice(0, 8) : [],
      };
    },
    [typed],
  );

  return (
    <div className="card">
      <h2>Start from a company, person, fund, or member of Congress</h2>
      <label className="sub" htmlFor="network-q">
        Type a ticker, company name, insider, fund manager, or House member
      </label>
      <div style={{ marginTop: 6 }}>
        <input
          id="network-q"
          value={q}
          onChange={(e) => setQ(e.target.value)}
          size={42}
          placeholder="AAPL, Apple, Tim Cook, Berkshire, BlackRock…"
          autoFocus
        />
      </div>
      {results.loading && typed.length >= 2 && <div className="muted" style={{ marginTop: 8 }}>Searching…</div>}
      {results.data && (
        <div className="grid2" style={{ marginTop: 12 }}>
          <div>
            <h3>Companies</h3>
            {results.data.companies.length === 0 ? (
              <div className="muted">No matching companies.</div>
            ) : (
              <ul>
                {results.data.companies.map((c) => (
                  <li key={c.cik}>
                    {c.ticker && <span className="ticker">{c.ticker}</span>}{" "}
                    <a href={hashFor("/network", { cik: String(c.cik) })}>{c.name}</a>{" "}
                    <span className="muted">CIK {c.cik}</span>
                  </li>
                ))}
              </ul>
            )}
          </div>
          <div>
            <h3>People, funds &amp; officials</h3>
            {results.data.people.length === 0 ? (
              <div className="muted">No matching investors or officials.</div>
            ) : (
              <ul>
                {results.data.people.map((p) => {
                  const target = p.investor_id ?? p.key;
                  return (
                    <li key={target}>
                      <a href={hashFor("/network", { id: target })}>{p.display_name}</a>{" "}
                      <span className="muted">
                        · {count(p.filings)} filing{p.filings === 1 ? "" : "s"}
                      </span>
                    </li>
                  );
                })}
              </ul>
            )}
          </div>
        </div>
      )}
      {watchlist.items.length > 0 && (
        <div className="quick-bar" style={{ marginTop: 12 }}>
          <span className="micro-label">From your watchlist</span>
          {watchlist.items.slice(0, 8).map((w) =>
            w.kind === "company" ? (
              <a key={`co-${w.cik}`} className="quick-link" href={hashFor("/network", { cik: String(w.cik) })}>
                {w.ticker ? `${w.ticker} · ` : ""}
                {w.name}
              </a>
            ) : (
              <a key={`inv-${w.id}`} className="quick-link" href={hashFor("/network", { id: w.id })}>
                {w.name}
              </a>
            ),
          )}
        </div>
      )}
    </div>
  );
}

function InterlockLeaders() {
  const req = useAsync((s) => getNetworkLeaders(25, s), []);
  return (
    <Loaded state={req}>
      {(res) => {
        const l = res.leaders;
        return (
          <>
            <div className="card">
              <h2>
                <Term id="interlock">Board interlocks</Term> across the market
              </h2>
              <div className="sub">
                <strong>{count(l.multi_board_people)}</strong> people currently sit as director or officer at two or
                more operating companies (Forms 3/4/5 filed in the last 18 months up to {l.as_of}; funds, trusts, bond
                funds, ETFs and partnerships are left out). Click any name or company to open its network map.
              </div>
              <div className="grid2" style={{ marginTop: 12 }}>
                <div>
                  <h3>People on the most boards</h3>
                  <table>
                    <thead>
                      <tr>
                        <th>Person</th>
                        <th className="num">Boards</th>
                        <th>Recent companies</th>
                      </tr>
                    </thead>
                    <tbody>
                      {l.people.map((p) => (
                        <tr key={p.investor_id}>
                          <td>
                            <a href={hashFor("/network", { id: p.investor_id })}>{p.name}</a>{" "}
                            <a className="muted" href={hashFor("/lookup", { id: p.investor_id })}>
                              (profile)
                            </a>
                          </td>
                          <td className="num">{count(p.companies_total)}</td>
                          <td className="net-leader-cos">
                            {p.companies.slice(0, 5).map((c, i) => (
                              <span key={c.cik}>
                                {i > 0 && ", "}
                                <a href={hashFor("/company", { cik: String(c.cik) })} title={`${c.name} · ${c.role} (${c.on})`}>
                                  {c.ticker ?? c.name}
                                </a>
                              </span>
                            ))}
                            {p.companies_total > 5 && (
                              <span className="muted"> +{count(p.companies_total - 5)} more</span>
                            )}
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
                <div>
                  <h3>Most connected companies</h3>
                  <table>
                    <thead>
                      <tr>
                        <th>Company</th>
                        <th className="num">Connected</th>
                        <th className="num">Shared people</th>
                      </tr>
                    </thead>
                    <tbody>
                      {l.companies.map((c) => (
                        <tr key={c.cik}>
                          <td>
                            {c.ticker && <span className="ticker">{c.ticker}</span>}{" "}
                            <a href={hashFor("/network", { cik: String(c.cik) })}>{c.name}</a>{" "}
                            <a className="muted" href={hashFor("/company", { cik: String(c.cik) })}>
                              (page)
                            </a>
                          </td>
                          <td className="num">{count(c.connected)}</td>
                          <td className="num">{count(c.shared_people)}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              </div>
              <div className="muted" style={{ marginTop: 10 }}>
                Biotech and healthcare venture partners often top this list because one partner sits on many portfolio
                boards at once. Only facts from SEC Forms 3/4/5; never a claim of coordination.
              </div>
            </div>
          </>
        );
      }}
    </Loaded>
  );
}

function EdgeTable({
  nodes,
  edges,
  opts,
}: {
  nodes: NetworkNode[];
  edges: NetworkEdge[];
  opts: { depth: number; all_time: boolean };
}) {
  const [q, setQ] = useState("");
  const byId = useMemo(() => new Map(nodes.map((n) => [n.id, n])), [nodes]);
  const needle = q.trim().toLowerCase();
  const rows = useMemo(() => {
    const sorted = [...edges].sort((a, b) => b.weight - a.weight || (b.on ?? "").localeCompare(a.on ?? ""));
    if (!needle) return sorted;
    return sorted.filter((e) => {
      const f = byId.get(e.from);
      const t = byId.get(e.to);
      return (
        e.label.toLowerCase().includes(needle) ||
        e.why.toLowerCase().includes(needle) ||
        (f && nodeDisplayName(f).toLowerCase().includes(needle)) ||
        (t && nodeDisplayName(t).toLowerCase().includes(needle))
      );
    });
  }, [edges, byId, needle]);

  return (
    <div className="card">
      <div className="card-head">
        <h2>All visible connections ({count(rows.length)})</h2>
        <input
          type="search"
          value={q}
          onChange={(e) => setQ(e.target.value)}
          placeholder="Filter by name, ticker or role…"
          aria-label="Filter connections"
        />
      </div>
      <table>
        <thead>
          <tr>
            <th>From</th>
            <th>Kind</th>
            <th>Connection</th>
            <th>To</th>
            <th>Evidence</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((e, i) => {
            const f = byId.get(e.from);
            const t = byId.get(e.to);
            const meta = edgeGroupMeta(e.kind);
            return (
              <tr key={`${e.from}-${e.to}-${e.kind}-${i}`}>
                <td>
                  {f ? (
                    <>
                      <a href={nodeNetworkHref(f, opts)}>{nodeDisplayName(f)}</a>{" "}
                      <a className="muted" href={nodePageHref(f)}>
                        (open)
                      </a>
                    </>
                  ) : (
                    e.from
                  )}
                </td>
                <td>
                  <span className="net-swatch" style={{ background: meta.colour }} aria-hidden="true" />{" "}
                  {edgeKindLabel(e.kind)}
                </td>
                <td>
                  <strong>{e.label}</strong>
                  <div className="muted net-table-why">{e.why}</div>
                </td>
                <td>
                  {t ? (
                    <>
                      <a href={nodeNetworkHref(t, opts)}>{nodeDisplayName(t)}</a>{" "}
                      <a className="muted" href={nodePageHref(t)}>
                        (open)
                      </a>
                    </>
                  ) : (
                    e.to
                  )}
                </td>
                <td>
                  {e.accession && e.url ? (
                    <ReceiptLink url={e.url} accession={e.accession}>
                      {e.on ?? "filing"}
                    </ReceiptLink>
                  ) : e.url ? (
                    <ExternalLink url={e.url}>{e.on ?? "source"}</ExternalLink>
                  ) : (
                    e.on ?? "–"
                  )}
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
      {rows.length === 0 && <div className="empty">No connections match the filter.</div>}
    </div>
  );
}

function NetworkView({ net, cik }: { net: NetworkData; cik: number | null }) {
  const [enabled, setEnabled] = useState<Set<EdgeGroup>>(() => new Set(ALL_EDGE_GROUPS));
  const [mode, setMode] = useState<"graph" | "table">("graph");

  const counts = useMemo(() => edgeGroupCounts(net.edges), [net.edges]);
  const filtered = useMemo(() => filterNetwork(net, enabled), [net, enabled]);
  const center = net.nodes.find((n) => n.id === net.center) ?? net.nodes[0] ?? null;

  const setParams = (next: { depth?: 1 | 2; all_time?: boolean }) => {
    const depth = next.depth ?? (net.depth === 2 ? 2 : 1);
    const allTime = next.all_time ?? net.all_time;
    navigate("/network", {
      cik: cik !== null ? String(cik) : undefined,
      id: cik === null ? net.center : undefined,
      depth: depth === 2 ? "2" : undefined,
      all_time: allTime ? "1" : undefined,
    });
  };

  const toggleGroup = (g: EdgeGroup) => {
    setEnabled((prev) => {
      const next = new Set(prev);
      if (next.has(g)) next.delete(g);
      else next.add(g);
      return next;
    });
  };

  return (
    <>
      <header className="company-head">
        <div>
          <div className="company-title-row">
            {center?.ticker && <span className="ticker ticker-lg">{center.ticker}</span>}
            <h2>{center ? center.label : net.center}</h2>
            {center && (
              <span className={`tag ${NODE_KIND_META[center.kind].textClass}`}>{nodeKindLabel(center.kind)}</span>
            )}
            {center && center.cik !== null && (
              <WatchButton item={{ kind: "company", cik: center.cik, name: center.label, ticker: center.ticker }} />
            )}
            {center && center.cik === null && (
              <WatchButton
                item={{ kind: "investor", id: center.id, name: center.label, sub: nodeKindLabel(center.kind) }}
              />
            )}
          </div>
          <div className="sub">
            {center && (
              <>
                <a href={nodePageHref(center)}>{center.cik !== null ? "Open company page" : "Open profile"}</a> ·{" "}
              </>
            )}
            <a href={hashFor("/network")}>Switch centre / leaderboard</a>
          </div>
        </div>
        <div className="net-controls">
          <div className="seg" role="group" aria-label="Hops">
            <button type="button" aria-pressed={net.depth === 1} onClick={() => setParams({ depth: 1 })}>
              1 hop
            </button>
            <button type="button" aria-pressed={net.depth === 2} onClick={() => setParams({ depth: 2 })}>
              2 hops
            </button>
          </div>
          <div className="seg" role="group" aria-label="Time window">
            <button type="button" aria-pressed={!net.all_time} onClick={() => setParams({ all_time: false })}>
              Current
            </button>
            <button type="button" aria-pressed={net.all_time} onClick={() => setParams({ all_time: true })}>
              All time
            </button>
          </div>
          <div className="seg" role="group" aria-label="Display">
            <button type="button" aria-pressed={mode === "graph"} onClick={() => setMode("graph")}>
              Graph
            </button>
            <button type="button" aria-pressed={mode === "table"} onClick={() => setMode("table")}>
              Table
            </button>
          </div>
        </div>
      </header>

      <div className="net-filter-bar" role="group" aria-label="Connection kinds">
        {EDGE_GROUPS.map((g) => {
          const n = counts[g.id];
          const on = enabled.has(g.id);
          return (
            <button
              key={g.id}
              type="button"
              className={on ? "net-chip on" : "net-chip"}
              aria-pressed={on}
              disabled={n === 0}
              onClick={() => toggleGroup(g.id)}
              title={g.label}
            >
              <span className="net-swatch" style={{ background: g.colour }} aria-hidden="true" />
              {g.short} <span className="muted">({count(n)})</span>
            </button>
          );
        })}
        {enabled.size < ALL_EDGE_GROUPS.length && (
          <button type="button" className="link-btn" onClick={() => setEnabled(new Set(ALL_EDGE_GROUPS))}>
            Show all
          </button>
        )}
      </div>

      <p className="sub" style={{ marginTop: 0 }}>
        {networkSummary(net)}
      </p>

      {mode === "graph" ? (
        <NetworkGraph key={`${net.center}-${net.depth}-${net.all_time}`} net={net} nodes={filtered.nodes} edges={filtered.edges} />
      ) : (
        <EdgeTable nodes={filtered.nodes} edges={filtered.edges} opts={{ depth: net.depth, all_time: net.all_time }} />
      )}

      <p className="muted" style={{ marginTop: 10 }}>
        Every line states one fact from an SEC or House filing and carries the receipt; people are joined only through
        the registry (never by guessing). Nothing here claims control, coordination or motive.
      </p>

      {cik !== null && <BoardInterlocksCard cik={cik} alwaysShow showNetworkLink={false} />}
    </>
  );
}

export function Network({ route }: { route: Route }) {
  const cikRaw = Number(route.params.cik ?? "");
  const cik = Number.isInteger(cikRaw) && cikRaw > 0 ? cikRaw : null;
  const id = cik === null ? (route.params.id ?? "").trim() : "";
  const depth: 1 | 2 = route.params.depth === "2" ? 2 : 1;
  const allTime = route.params.all_time === "1";

  const hasCenter = cik !== null || id.length > 0;
  const req = useAsync(
    (s) =>
      cik !== null
        ? getNetwork({ cik }, { depth, all_time: allTime }, s)
        : id
          ? getNetwork({ id }, { depth, all_time: allTime }, s)
          : Promise.resolve(null),
    [cik, id, depth, allTime],
  );

  if (!hasCenter) {
    return (
      <>
        <NetworkPicker />
        <InterlockLeaders />
      </>
    );
  }

  return (
    <Loaded state={req}>
      {(res) => {
        if (!res) return null;
        if (!res.network) {
          return (
            <div className="card">
              <div className="notice">
                No company or registry investor found for <code>{cik !== null ? `CIK ${cik}` : id}</code>.
              </div>
              <p>
                <a href={hashFor("/network")}>← Back to Network explorer</a>
              </p>
            </div>
          );
        }
        return <NetworkView net={res.network} cik={cik} />;
      }}
    </Loaded>
  );
}
