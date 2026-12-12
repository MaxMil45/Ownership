import { getModels, type ModelReliabilityBin, type ModelRunView, type ModelSkillSummary, type ModelSpecView } from "../api";
import { count } from "../format";
import { calibrationLine } from "../modelText";
import { CalibrationPlot, YearBars } from "../ResearchCharts";
import { signedPct } from "../researchText";
import { Loaded } from "../ui";
import { ResearchTabs } from "./Research";
import { useAsync } from "../useAsync";

function pct(v: number | null | undefined, digits = 1): string {
  if (v === null || v === undefined || !Number.isFinite(v)) return "–";
  const t = (v * 100).toFixed(digits);
  if (Number(t) === 0) return `${(0).toFixed(digits)}%`;
  return `${v > 0 ? "+" : ""}${t}%`;
}

function num(v: number | null | undefined, digits = 4): string {
  if (v === null || v === undefined || !Number.isFinite(v)) return "–";
  return v.toFixed(digits);
}

function VerdictTag({ verdict, noLiveEdge }: { verdict: ModelRunView["verdict"]; noLiveEdge: boolean }) {
  if (noLiveEdge) {
    return <span className="tag warn">No live edge</span>;
  }
  if (verdict === "pass") {
    return <span className="tag">Pass (local detail enabled)</span>;
  }
  if (verdict === "kill") {
    return <span className="tag warn">Kill (below threshold)</span>;
  }
  return <span className="tag">Not shown</span>;
}

function ReliabilityChart({ bins }: { bins: ModelReliabilityBin[] }) {
  if (bins.length === 0) return null;
  return (
    <CalibrationPlot
      bins={bins.map((b) => ({ bin: b.bin, cases: b.count, predicted: b.mean_pred, observed: b.mean_obs }))}
      label="Calibration: predicted chance against how often it happened"
    />
  );
}

function SkillRow({ label, s }: { label: string; s: ModelSkillSummary }) {
  return (
    <tr>
      <td>{label}</td>
      <td className="num">
        {count(s.n)} ({count(s.positives)})
      </td>
      <td className="num">{num(s.ll_baseline, 4)}</td>
      <td className="num">{num(s.ll_model, 4)}</td>
      <td className="num">{pct(s.ll_skill, 2)}</td>
      <td>
        {s.skill_ci_low != null && s.skill_ci_high != null
          ? `${pct(s.skill_ci_low, 2)} to ${pct(s.skill_ci_high, 2)}`
          : "too few"}
      </td>
      <td className="num">{pct(s.brier_skill, 2)}</td>
      <td className="num">{num(s.roc_auc, 3)}</td>
      <td className="num">{num(s.ece, 4)}</td>
    </tr>
  );
}

function ModelCard({ m }: { m: ModelSpecView }) {
  const run = m.latest_run;
  return (
    <div className="card">
      <div style={{ display: "flex", alignItems: "baseline", gap: 10, flexWrap: "wrap" }}>
        <h2>
          <code>{m.model_id}</code>
        </h2>
        <span className="tag">Track {m.track}</span>
        {m.survivors_only && <span className="tag warn">survivors only</span>}
        {run && <VerdictTag verdict={run.verdict} noLiveEdge={run.no_live_edge} />}
      </div>
      <div className="sub">
        Method <code>{m.method}</code> · Spec SHA-256 <code>{m.spec_sha256.slice(0, 12)}</code> · Lockbox{" "}
        <code>
          {m.lockbox_start}..{m.lockbox_end}
        </code>
      </div>

      {!run && (
        <div className="empty" style={{ marginTop: 10 }}>
          Not trained yet. Run <code>oe model-train {m.name}</code> (walk-forward only) or{" "}
          <code>oe model-train {m.name} --open-lockbox</code> (single-look lockbox) and reload.
        </div>
      )}

      {run && (
        <>
          <p className="sub" style={{ marginTop: 8 }}>
            Run #{run.run_id} on {run.ran_at.slice(0, 10)} · ledger to {run.ledger_date ?? "?"}
            {run.price_end ? ` · prices to ${run.price_end}` : ""} · positive walk-forward folds:{" "}
            <strong>
              {run.metrics.positive_folds}/{run.metrics.total_folds}
            </strong>
            {m.track === 1 && (
              <>
                {" "}
                · Form 15/25 deregistrations in the {m.horizon_days}-day window (kept as y=0):{" "}
                {count(run.metrics.deregistered_30d)}
              </>
            )}
          </p>

          <table>
            <thead>
              <tr>
                <th>Split</th>
                <th className="num">Cases (pos)</th>
                <th className="num">LL baseline</th>
                <th className="num">LL model</th>
                <th className="num">LL skill</th>
                <th>Two-way CI</th>
                <th className="num">Brier skill</th>
                <th className="num">ROC AUC</th>
                <th className="num">ECE</th>
              </tr>
            </thead>
            <tbody>
              <SkillRow label="Walk-forward OOS" s={run.metrics.pooled_walkforward} />
              {run.metrics.lockbox && <SkillRow label="Lockbox (single-look)" s={run.metrics.lockbox} />}
            </tbody>
          </table>
          {run.metrics.lockbox_withheld && (
            <p className="muted">
              Lockbox kept closed: the spec's condition for opening it was not met ({run.metrics.lockbox_withheld}).
              The window stays unspent.
            </p>
          )}

          {run.metrics.folds.length > 0 && (
            <div className="grid2" style={{ marginTop: 14 }}>
              <div>
                <h3 className="chart-title">Year by year: less prediction error than the baseline</h3>
                <YearBars
                  years={run.metrics.folds.map((f) => String(f.year))}
                  series={[{ label: "This model", color: "var(--s1)", values: run.metrics.folds.map((f) => f.ll_skill) }]}
                  label={`${m.model_id}: walk-forward skill per test year`}
                  height={240}
                  format={(v) => signedPct(v, 2)}
                  extra={{ title: "Test cases", values: run.metrics.folds.map((f) => count(f.test_n)) }}
                />
              </div>
              {run.reliability.length > 0 && (
                <div>
                  <h3 className="chart-title">Calibration (10 equal-count groups)</h3>
                  <ReliabilityChart bins={run.reliability} />
                </div>
              )}
            </div>
          )}

          {run.metrics.folds.length > 0 && (
            <details className="table-view" style={{ marginTop: 12 }}>
              <summary>Walk-forward folds by year ({run.metrics.folds.length})</summary>
              <table>
                <thead>
                  <tr>
                    <th className="num">Year</th>
                    <th className="num">Train</th>
                    <th className="num">Test</th>
                    <th className="num">Pos</th>
                    <th className="num">LL base</th>
                    <th className="num">LL model</th>
                    <th className="num">LL skill</th>
                    <th className="num">ROC AUC</th>
                    <th className="num">ECE</th>
                  </tr>
                </thead>
                <tbody>
                  {run.metrics.folds.map((f) => (
                    <tr key={f.year}>
                      <td className="num">{f.year}</td>
                      <td className="num">{count(f.train_n)}</td>
                      <td className="num">{count(f.test_n)}</td>
                      <td className="num">{count(f.positives)}</td>
                      <td className="num">{num(f.ll_baseline, 4)}</td>
                      <td className="num">{num(f.ll_model, 4)}</td>
                      <td className="num">{pct(f.ll_skill, 2)}</td>
                      <td className="num">{num(f.roc_auc, 3)}</td>
                      <td className="num">{num(f.ece, 4)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </details>
          )}

          {run.weights.features.length > 0 && (
            <details className="table-view" style={{ marginTop: 10 }}>
              <summary>
                Standardised weights (λ={run.weights.lambda}, {calibrationLine(run.weights)})
              </summary>
              <table>
                <thead>
                  <tr>
                    <th>Feature</th>
                    <th className="num">Weight</th>
                    <th className="num">Train mean</th>
                    <th className="num">Train std</th>
                  </tr>
                </thead>
                <tbody>
                  {run.weights.features.map((w) => (
                    <tr key={w.name}>
                      <td>
                        <code>{w.name}</code>
                      </td>
                      <td className="num">{w.weight >= 0 ? `+${num(w.weight, 4)}` : num(w.weight, 4)}</td>
                      <td className="num">{num(w.mean, 4)}</td>
                      <td className="num">{num(w.std, 4)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </details>
          )}
        </>
      )}
    </div>
  );
}

export function Models() {
  const state = useAsync((s) => getModels(s), []);
  return (
    <>
    <ResearchTabs current="/models" />
    <Loaded state={state}>
      {(data) => (
        <>
          <div className="notice">
            <strong>{data.caveat}</strong> Pre-registered models under ADR 0016 (<code>{data.method}</code>). Models
            are evaluated by purged and embargoed walk-forward out-of-sample log-loss skill (
            <code>1 − LL_model / LL_baseline</code>) and a single-look lockbox. Estimates never appear in alerts,
            webhooks, the browser extension, the event feed, or cross-company rankings.
          </div>
          {data.models.map((m) => (
            <ModelCard key={m.model_id} m={m} />
          ))}
        </>
      )}
    </Loaded>
    </>
  );
}
