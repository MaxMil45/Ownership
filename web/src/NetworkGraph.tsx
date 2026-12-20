import { useMemo, useRef, useState } from "react";
import type { NetworkEdge, NetworkGraph as NetworkData, NetworkNode } from "./api";
import { useWidth } from "./charts";
import { count } from "./format";
import {
  edgeGroupMeta,
  edgeKindLabel,
  fitLabel,
  layoutNetwork,
  NODE_KIND_META,
  nodeDisplayName,
  nodeKindLabel,
  nodeNetworkHref,
  nodePageHref,
  nodeShortName,
  type PositionedEdge,
  type PositionedNode,
} from "./networkLayout";
import { navigate } from "./router";
import { ExternalLink, ReceiptLink } from "./ui";

const INITIAL_INSPECTOR_EDGES = 16;

function EvidenceLink({ edge }: { edge: NetworkEdge }) {
  if (edge.accession && edge.url) {
    return (
      <ReceiptLink url={edge.url} accession={edge.accession}>
        {edge.on ?? "filing"}
      </ReceiptLink>
    );
  }
  if (edge.url) {
    return <ExternalLink url={edge.url}>{edge.on ?? "source filing"}</ExternalLink>;
  }
  if (edge.accession) {
    return <code>{edge.accession}</code>;
  }
  return <span className="muted">{edge.on ?? "–"}</span>;
}

function NodeShape({ p, isCenter }: { p: PositionedNode; isCenter: boolean }) {
  const fill = isCenter ? "var(--text-primary)" : NODE_KIND_META[p.node.kind].colour;
  const r = p.r;
  if (p.node.kind === "company") {
    const w = isCenter ? r * 2.2 : r * 1.9;
    const h = isCenter ? r * 1.55 : r * 1.45;
    return <rect x={p.x - w / 2} y={p.y - h / 2} width={w} height={h} rx={5} fill={fill} className="net-shape" />;
  }
  if (p.node.kind === "fund") {
    const d = r * 1.25;
    const pts = `${p.x},${p.y - d} ${p.x + d},${p.y} ${p.x},${p.y + d} ${p.x - d},${p.y}`;
    return <polygon points={pts} fill={fill} className="net-shape" />;
  }
  if (p.node.kind === "official") {
    return (
      <>
        <circle cx={p.x} cy={p.y} r={r + 3} fill="none" stroke={fill} strokeWidth={1.6} className="net-official-halo" />
        <circle cx={p.x} cy={p.y} r={r} fill={fill} className="net-shape" />
      </>
    );
  }
  return <circle cx={p.x} cy={p.y} r={r} fill={fill} className="net-shape" />;
}

function NodeInspector({
  node,
  isCenter,
  edges,
  nodeById,
  opts,
  onSelectNode,
  onSelectEdge,
}: {
  node: NetworkNode;
  isCenter: boolean;
  edges: PositionedEdge[];
  nodeById: Map<string, NetworkNode>;
  opts: { depth: number; all_time: boolean };
  onSelectNode: (id: string) => void;
  onSelectEdge: (key: string) => void;
}) {
  const [showAll, setShowAll] = useState(false);
  const mine = useMemo(
    () =>
      edges
        .filter((e) => e.edge.from === node.id || e.edge.to === node.id)
        .sort((a, b) => b.edge.weight - a.edge.weight || a.edge.label.localeCompare(b.edge.label)),
    [edges, node.id],
  );
  const visible = showAll ? mine : mine.slice(0, INITIAL_INSPECTOR_EDGES);

  return (
    <div className="net-inspector-body">
      <div className="net-ins-head">
        <span className={`tag ${NODE_KIND_META[node.kind].textClass}`}>{nodeKindLabel(node.kind)}</span>
        {node.depth === 0 && <span className="tag">Centre</span>}
        {node.depth > 0 && <span className="muted">Hop {node.depth}</span>}
      </div>
      <h3>{nodeDisplayName(node)}</h3>
      {node.summary && <p className="sub">{node.summary}</p>}
      <div className="net-ins-actions">
        {!isCenter && (
          <a className="btn-link" href={nodeNetworkHref(node, opts)}>
            Center graph here
          </a>
        )}
        <a href={nodePageHref(node)}>{node.cik !== null ? "Open company page →" : "Open profile →"}</a>
      </div>
      {node.more !== null && node.more > 0 && (
        <div className="muted net-ins-more">
          +{count(node.more)} more connection{node.more === 1 ? "" : "s"} found for this node and not shown at this cap.
        </div>
      )}
      <h4 className="net-ins-subhead">
        Shown connections ({count(mine.length)})
      </h4>
      {mine.length === 0 ? (
        <p className="muted">No connections visible under the active filters.</p>
      ) : (
        <ul className="net-edge-list">
          {visible.map((pe) => {
            const e = pe.edge;
            const otherId = e.from === node.id ? e.to : e.from;
            const other = nodeById.get(otherId);
            const meta = edgeGroupMeta(e.kind);
            return (
              <li key={pe.key} className="net-edge-item">
                <div className="net-edge-top">
                  <span className="net-swatch" style={{ background: meta.colour }} aria-hidden="true" />
                  <button type="button" className="link-btn net-edge-other" onClick={() => onSelectNode(otherId)}>
                    {other ? nodeDisplayName(other) : otherId}
                  </button>
                  <button type="button" className="link-btn muted net-edge-why-btn" onClick={() => onSelectEdge(pe.key)}>
                    details
                  </button>
                </div>
                <div className="net-edge-meta">
                  <strong>{e.label}</strong>
                  {" · "}
                  <EvidenceLink edge={e} />
                </div>
              </li>
            );
          })}
        </ul>
      )}
      {mine.length > INITIAL_INSPECTOR_EDGES && (
        <button type="button" className="link-btn" onClick={() => setShowAll(!showAll)}>
          {showAll ? "Show fewer" : `Show all ${count(mine.length)} connections`}
        </button>
      )}
    </div>
  );
}

function EdgeInspector({
  pe,
  nodeById,
  onSelectNode,
}: {
  pe: PositionedEdge;
  nodeById: Map<string, NetworkNode>;
  onSelectNode: (id: string) => void;
}) {
  const e = pe.edge;
  const from = nodeById.get(e.from);
  const to = nodeById.get(e.to);
  const meta = edgeGroupMeta(e.kind);
  return (
    <div className="net-inspector-body">
      <div className="net-ins-head">
        <span className="net-swatch" style={{ background: meta.colour }} aria-hidden="true" />
        <span className="muted">{edgeKindLabel(e.kind)}</span>
      </div>
      <h3>{e.label}</h3>
      <div className="net-edge-ends">
        <div>
          <span className="muted">From: </span>
          <button type="button" className="link-btn" onClick={() => onSelectNode(e.from)}>
            {from ? nodeDisplayName(from) : e.from}
          </button>
        </div>
        <div>
          <span className="muted">To: </span>
          <button type="button" className="link-btn" onClick={() => onSelectNode(e.to)}>
            {to ? nodeDisplayName(to) : e.to}
          </button>
        </div>
      </div>
      <p className="net-edge-why">{e.why}</p>
      <dl className="net-edge-facts">
        {e.since && e.on && e.since !== e.on && (
          <>
            <dt>Period</dt>
            <dd>
              {e.since} to {e.on}
            </dd>
          </>
        )}
        {e.on && (!e.since || e.since === e.on) && (
          <>
            <dt>Dated / filed</dt>
            <dd>{e.on}</dd>
          </>
        )}
        <dt>Evidence</dt>
        <dd>
          <EvidenceLink edge={e} />
        </dd>
      </dl>
    </div>
  );
}

/**
 * Interactive SVG network graph with concentric rings, multi-edge curves,
 * pan/zoom controls, keyboard focus, and a side evidence inspector.
 */
export function NetworkGraph({
  net,
  nodes,
  edges,
}: {
  net: NetworkData;
  nodes: NetworkNode[];
  edges: NetworkEdge[];
}) {
  const [wrapRef, measuredWidth] = useWidth<HTMLDivElement>(820);
  const width = Math.max(420, measuredWidth);
  const height = nodes.length > 45 ? 640 : 540;
  const layout = useMemo(() => layoutNetwork(nodes, edges, net.center, width, height), [nodes, edges, net.center, width, height]);
  const nodeById = useMemo(() => new Map(nodes.map((n) => [n.id, n])), [nodes]);

  const [selectedNodeId, setSelectedNodeId] = useState<string>(net.center);
  const [selectedEdgeKey, setSelectedEdgeKey] = useState<string | null>(null);
  const [hoverNodeId, setHoverNodeId] = useState<string | null>(null);
  const [zoom, setZoom] = useState(1);
  const [pan, setPan] = useState({ x: 0, y: 0 });
  const dragRef = useRef<{ sx: number; sy: number; px: number; py: number } | null>(null);

  // If the graph changed and the selected node is gone, fall back to the centre.
  const activeNodeId = nodeById.has(selectedNodeId) ? selectedNodeId : net.center;
  const activeEdge = selectedEdgeKey ? layout.edges.find((e) => e.key === selectedEdgeKey) ?? null : null;
  const activeNode = nodeById.get(activeNodeId) ?? nodes[0] ?? null;

  const focusId = hoverNodeId ?? (activeEdge ? null : activeNodeId !== net.center ? activeNodeId : null);
  const focusNeighbours = useMemo(() => {
    const s = new Set<string>();
    if (!focusId) return s;
    s.add(focusId);
    for (const pe of layout.edges) {
      if (pe.edge.from === focusId) s.add(pe.edge.to);
      if (pe.edge.to === focusId) s.add(pe.edge.from);
    }
    return s;
  }, [focusId, layout.edges]);

  const showAllDepth2Labels = nodes.length <= 42;
  const opts = { depth: net.depth, all_time: net.all_time };

  const cx = width / 2;
  const cy = height / 2;
  const transform = `translate(${(pan.x + cx * (1 - zoom)).toFixed(1)}, ${(pan.y + cy * (1 - zoom)).toFixed(1)}) scale(${zoom.toFixed(3)})`;

  const recenterOn = (n: NetworkNode) => {
    if (n.id === net.center) return;
    navigate("/network", {
      cik: n.cik !== null ? String(n.cik) : undefined,
      id: n.cik === null ? n.id : undefined,
      depth: net.depth === 2 ? "2" : undefined,
      all_time: net.all_time ? "1" : undefined,
    });
  };

  return (
    <div className="net-stage">
      <div className="net-canvas-card card">
        <div className="net-legend-row">
          <div className="net-shape-legend" aria-label="Node types">
            <span className="net-key">
              <svg width="14" height="14" aria-hidden="true">
                <rect x="1" y="3" width="12" height="8" rx="2" fill="var(--s1)" />
              </svg>
              Company
            </span>
            <span className="net-key">
              <svg width="14" height="14" aria-hidden="true">
                <circle cx="7" cy="7" r="5" fill="var(--s2)" />
              </svg>
              Person
            </span>
            <span className="net-key">
              <svg width="14" height="14" aria-hidden="true">
                <polygon points="7,1 13,7 7,13 1,7" fill="var(--s3)" />
              </svg>
              Fund / org
            </span>
            <span className="net-key">
              <svg width="14" height="14" aria-hidden="true">
                <circle cx="7" cy="7" r="6" fill="none" stroke="var(--s4)" strokeWidth="1.4" />
                <circle cx="7" cy="7" r="3.8" fill="var(--s4)" />
              </svg>
              Congress
            </span>
          </div>
          <div className="net-zoom-controls" role="group" aria-label="Zoom controls">
            <button
              type="button"
              className="net-zoom-btn"
              aria-label="Zoom in"
              onClick={() => setZoom((z) => Math.min(3, Math.round((z + 0.25) * 100) / 100))}
            >
              +
            </button>
            <button
              type="button"
              className="net-zoom-btn"
              aria-label="Zoom out"
              onClick={() => setZoom((z) => Math.max(0.6, Math.round((z - 0.25) * 100) / 100))}
            >
              −
            </button>
            <button
              type="button"
              className="net-zoom-btn"
              onClick={() => {
                setZoom(1);
                setPan({ x: 0, y: 0 });
              }}
            >
              Reset
            </button>
          </div>
        </div>

        <div
          className="net-svg-wrap"
          ref={wrapRef}
          onPointerDown={(e) => {
            if ((e.target as Element).closest(".net-node, .net-edge-group")) return;
            dragRef.current = { sx: e.clientX, sy: e.clientY, px: pan.x, py: pan.y };
            (e.currentTarget as HTMLDivElement).setPointerCapture(e.pointerId);
          }}
          onPointerMove={(e) => {
            if (!dragRef.current) return;
            setPan({
              x: dragRef.current.px + (e.clientX - dragRef.current.sx),
              y: dragRef.current.py + (e.clientY - dragRef.current.sy),
            });
          }}
          onPointerUp={() => {
            dragRef.current = null;
          }}
          onPointerCancel={() => {
            dragRef.current = null;
          }}
        >
          <svg
            width={width}
            height={height}
            role="group"
            aria-label={`Ownership network with ${nodes.length} nodes and ${edges.length} connections`}
          >
            <defs>
              <marker
                id="net-arrow"
                viewBox="0 0 10 10"
                refX="8"
                refY="5"
                markerWidth="6"
                markerHeight="6"
                orient="auto-start-reverse"
              >
                <path d="M 0 1.5 L 8.5 5 L 0 8.5 z" fill="var(--text-secondary)" />
              </marker>
            </defs>
            <g transform={transform}>
              {/* Edges */}
              {layout.edges.map((pe) => {
                const meta = edgeGroupMeta(pe.edge.kind);
                const isSelected = activeEdge?.key === pe.key;
                const touchesFocus =
                  focusId !== null && (pe.edge.from === focusId || pe.edge.to === focusId);
                const dimmed =
                  (activeEdge !== null && !isSelected) ||
                  (focusId !== null && !touchesFocus);
                const opacity = isSelected ? 0.95 : dimmed ? 0.14 : touchesFocus ? 0.85 : 0.48;
                const strokeWidth = (isSelected ? 2.4 : 1.1) + pe.edge.weight * 2.4;
                return (
                  <g
                    key={pe.key}
                    className="net-edge-group"
                    onClick={() => setSelectedEdgeKey(pe.key)}
                  >
                    <path
                      d={pe.d}
                      fill="none"
                      stroke={meta.colour}
                      strokeWidth={strokeWidth}
                      strokeOpacity={opacity}
                      strokeDasharray={meta.dash}
                      markerEnd={pe.directed ? "url(#net-arrow)" : undefined}
                    />
                    <path d={pe.d} fill="none" stroke="transparent" strokeWidth={12}>
                      <title>{`${pe.edge.label} — click for filing evidence`}</title>
                    </path>
                  </g>
                );
              })}

              {/* Nodes */}
              {layout.nodes.map((p) => {
                const isCenter = p.node.id === net.center;
                const isSelected = !activeEdge && activeNodeId === p.node.id;
                const inEdge = activeEdge !== null && (activeEdge.edge.from === p.node.id || activeEdge.edge.to === p.node.id);
                const dimmed =
                  (activeEdge !== null && !inEdge) ||
                  (focusId !== null && !focusNeighbours.has(p.node.id));
                const showLabel =
                  isCenter ||
                  isSelected ||
                  inEdge ||
                  p.node.id === hoverNodeId ||
                  (focusId !== null && focusNeighbours.has(p.node.id)) ||
                  p.node.depth === 1 ||
                  showAllDepth2Labels;

                const right = Math.cos(p.angle) >= -0.05;
                const labelX = isCenter ? p.x : p.x + (right ? p.r + 7 : -p.r - 7);
                const labelY = isCenter ? p.y + p.r + 16 : p.y + 4;
                const anchor = isCenter ? "middle" : right ? "start" : "end";
                const text = isCenter
                  ? fitLabel(nodeDisplayName(p.node), 28)
                  : nodeShortName(p.node, p.node.depth === 1 ? 20 : 16);

                return (
                  <g
                    key={p.node.id}
                    className="net-node"
                    tabIndex={0}
                    role="button"
                    aria-pressed={isSelected}
                    aria-label={`${nodeDisplayName(p.node)} (${nodeKindLabel(p.node.kind)})${p.node.summary ? `, ${p.node.summary}` : ""}`}
                    opacity={dimmed ? 0.25 : 1}
                    onMouseEnter={() => setHoverNodeId(p.node.id)}
                    onMouseLeave={() => setHoverNodeId((cur) => (cur === p.node.id ? null : cur))}
                    onFocus={() => setHoverNodeId(p.node.id)}
                    onBlur={() => setHoverNodeId((cur) => (cur === p.node.id ? null : cur))}
                    onClick={() => {
                      setSelectedEdgeKey(null);
                      setSelectedNodeId(p.node.id);
                    }}
                    onDoubleClick={() => recenterOn(p.node)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" || e.key === " ") {
                        e.preventDefault();
                        setSelectedEdgeKey(null);
                        setSelectedNodeId(p.node.id);
                      }
                    }}
                  >
                    {(isSelected || inEdge) && (
                      <circle cx={p.x} cy={p.y} r={p.r + 6} className="net-select-ring" />
                    )}
                    <NodeShape p={p} isCenter={isCenter} />
                    {p.node.more !== null && p.node.more > 0 && !isCenter && (
                      <text x={p.x} y={p.y - p.r - 4} textAnchor="middle" className="net-more-badge">
                        +{p.node.more}
                      </text>
                    )}
                    {showLabel && (
                      <text
                        x={labelX}
                        y={labelY}
                        textAnchor={anchor}
                        className={isCenter ? "net-label net-label-center" : "net-label"}
                      >
                        {text}
                      </text>
                    )}
                  </g>
                );
              })}
            </g>
          </svg>
        </div>

        <div className="muted net-canvas-hint">
          Click any node or line to inspect its filing evidence. Double-click a node (or use the panel) to re-centre the
          graph there. Drag the background to pan.
        </div>
      </div>

      <aside className="card net-inspector" aria-label="Selection details">
        {activeEdge ? (
          <EdgeInspector
            pe={activeEdge}
            nodeById={nodeById}
            onSelectNode={(id) => {
              setSelectedEdgeKey(null);
              setSelectedNodeId(id);
            }}
          />
        ) : activeNode ? (
          <NodeInspector
            node={activeNode}
            isCenter={activeNode.id === net.center}
            edges={layout.edges}
            nodeById={nodeById}
            opts={opts}
            onSelectNode={(id) => {
              setSelectedEdgeKey(null);
              setSelectedNodeId(id);
            }}
            onSelectEdge={(key) => setSelectedEdgeKey(key)}
          />
        ) : (
          <div className="muted">Select a node or connection to see its filing evidence.</div>
        )}
      </aside>
    </div>
  );
}
