import { useState } from "react";
import { getResearch, type ForwardStatus, type ResearchSummary, type ResearchTarget } from "../api";
import { count } from "../format";
import {
  CalibrationPlot,
  ForwardMonths,
  ForwardTimeline,
  IntervalChart,
  RankedBars,
  YearBars,
  type IntervalRow,
} from "../ResearchCharts";
import {
  armRows,
  candidateRow,
  dayName,
  featureLabel,
  focusRow,
  forwardMonths,
  forwardProgress,
  gateChecks,
  headline,
  learnerRows,
  lessError,
  rangeText,
  signedPct,
} from "../researchText";
import { Loaded, Term } from "../ui";
import { useAsync } from "../useAsync";

/** The tab strip shared by the four research & evidence pages. */
export function ResearchTabs({ current }: { current: "/history" | "/research" | "/studies" | "/models" }) {
  const tabs = [
    { path: "/research", label: "Prediction research" },
    { path: "/history", label: "What happened after" },
    { path: "/studies", label: "Studies" },
    { path: "/models", label: "Earlier models" },
  ] as const;
  return (
    <nav className="tabs" aria-label="Research sections">
      {tabs.map((t) => (
        <a key={t.path} href={`#${t.path}`} aria-current={current === t.path ? "page" : undefined}>
          {t.label}
        </a>
      ))}
    </nav>
  );
}

function Verdict({ ok }: { ok: boolean }) {
  return ok ? (
    <span className="verdict ok">
      <span aria-hidden="true">✓</span> Passed its checks
    </span>
  ) : (
    <span className="verdict no">
      <span aria-hidden="true">✕</span> Did not pass
    </span>
  );
}

function QuestionCard({
  t,
  selected,
  onPick,
}: {
  t: ResearchTarget;
  selected: boolean;
  onPick: () => void;
}) {
  const c = candidateRow(t);
  const f = focusRow(t);
  const shown = c ?? f;
  return (
    <button type="button" className={selected ? "qcard on" : "qcard"} aria-pressed={selected} onClick={onPick}>
      <span className="qcard-top">
        <span className="section-title">{t.short}</span>
        <Verdict ok={c !== null} />
      </span>
      <span className="qcard-q">{t.question}</span>
      <span className="qcard-big">{signedPct(shown?.vs_base?.skill)}</span>
      <span className="qcard-note">
        less prediction error than the simple baseline
        {shown?.roc_auc != null
          ? ` · given one case where it happened and one where it did not, it rates the first higher ${(shown.roc_auc * 100).toFixed(0)}% of the time`
          : ""}
      </span>
      <span className="qcard-foot">
        {count(t.scored_rows ?? 0)} past cases · {count(t.issuers ?? 0)} companies · {t.first_year}–{t.last_year}
      </span>
    </button>
  );
}

function FeatureSets({ t, s }: { t: ResearchTarget; s: ResearchSummary }) {
  const [vs, setVs] = useState<"base" | "r1">("base");
  const rows: IntervalRow[] = armRows(t)
    .filter((r) => (vs === "base" ? true : r.arm !== "base"))
    .map((r) => {
      const iv = vs === "base" ? r.vs_base : r.vs_r1;
      const isRef = (vs === "base" && r.arm === "base") || (vs === "r1" && r.arm === "r1_full");
      return {
        key: r.arm,
        label: r.arm_label,
        sub: `${r.features ?? "?"} inputs${r.graduates ? " · passed" : ""}`,
        value: isRef ? 0 : (iv?.skill ?? null),
        low: isRef ? null : (iv?.low ?? null),
        high: isRef ? null : (iv?.high ?? null),
        tone: isRef ? "ref" : r.graduates ? "pick" : "plain",
        note: isRef ? "The yardstick: every other row is measured against it." : undefined,
      };
    });
  return (
    <div className="card big-card">
      <div className="card-head">
        <div>
          <h2>How much each set of inputs helps</h2>
          <p className="sub">
            Each dot is how much less <Term id="log_loss">prediction error</Term> a model made than the{" "}
            {vs === "base" ? "simple baseline" : "Round 1 model"}, on years it had never seen. The line is the range
            after allowing for {s.k_comparisons} comparisons made at once. Further right is better; a line crossing
            zero means it could be luck.
          </p>
        </div>
        <div className="seg" role="group" aria-label="Measure against">
          <button type="button" aria-pressed={vs === "base"} onClick={() => setVs("base")}>
            vs baseline
          </button>
          <button type="button" aria-pressed={vs === "r1"} onClick={() => setVs("r1")}>
            vs Round 1
          </button>
        </div>
      </div>
      <IntervalChart
        rows={rows}
        refs={vs === "r1" ? [{ x: s.gates.min_lift, label: `needed: ${signedPct(s.gates.min_lift)}` }] : []}
        valueTitle={vs === "base" ? "Less error than baseline" : "Less error than Round 1"}
        label={`${t.short}: prediction error saved by each feature set, ${vs === "base" ? "against the baseline" : "against Round 1"}, with adjusted ranges.`}
      />
      <div className="legend">
        <span>
          <i className="sw" style={{ background: "var(--s1)" }} aria-hidden="true" /> Passed every registered check
        </span>
        <span>
          <i className="sw" style={{ background: "var(--text-muted)" }} aria-hidden="true" /> Did not pass, or not
          tested against the checks
        </span>
      </div>
    </div>
  );
}

function Years({ t }: { t: ResearchTarget }) {
  const r1 = armRows(t).find((r) => r.arm === "r1_full");
  const f = focusRow(t);
  const years = (f?.per_year ?? []).map((y) => String(y.year));
  if (!f || years.length === 0) return null;
  const r1ByYear = new Map((r1?.per_year ?? []).map((y) => [y.year, y.skill_vs_base]));
  return (
    <div className="card">
      <h2>Year by year</h2>
      <p className="sub">
        Less prediction error than the baseline in each test year. Each year was predicted by a model trained only on
        earlier years.
      </p>
      <YearBars
        years={years}
        label={`${t.short}: prediction error saved per test year`}
        series={[
          ...(r1 && r1 !== f
            ? [{ label: "Round 1", color: "var(--s2)", values: (f.per_year ?? []).map((y) => r1ByYear.get(y.year) ?? null) }]
            : []),
          { label: f.arm_label, color: "var(--s1)", values: (f.per_year ?? []).map((y) => y.skill_vs_base) },
        ]}
        extra={{ title: "Cases", values: (f.per_year ?? []).map((y) => count(y.cases)) }}
      />
    </div>
  );
}

function Calibration({ t, s }: { t: ResearchTarget; s: ResearchSummary }) {
  const f = focusRow(t);
  if (!f?.reliability?.length) return null;
  const over = f.ece_high !== null && f.ece_high > s.gates.max_ece;
  return (
    <div className="card">
      <h2>When it says 30%, does it happen 30% of the time?</h2>
      <p className="sub">
        Cases sorted into ten equal groups by the chance the model gave. Points on the dashed line mean the chances
        can be read at face value. <Term id="calibration">Calibration</Term> error (ECE):{" "}
        <b>{f.ece?.toFixed(4) ?? "–"}</b> (limit {s.gates.max_ece.toFixed(2)})
        {over ? `; its 95% range reaches ${f.ece_high!.toFixed(3)}, above the limit` : ""}.
      </p>
      <CalibrationPlot bins={f.reliability} label={`${t.short}: predicted chance against how often it happened`} />
    </div>
  );
}

function Learners({ t, s }: { t: ResearchTarget; s: ResearchSummary }) {
  const rows: IntervalRow[] = learnerRows(t).map((r) => ({
    key: r.learner,
    label: r.learner_label,
    sub: r.hypothesis === "H2" ? "comparison H2" : "H1 learner, for reference",
    value: r.vs_r1?.skill ?? null,
    low: r.vs_r1?.low ?? null,
    high: r.vs_r1?.high ?? null,
    tone: r.graduates ? "pick" : "plain",
  }));
  if (rows.length === 0) return null;
  return (
    <div className="card">
      <h2>Different learning methods, same inputs</h2>
      <p className="sub">
        Five methods trained on all inputs, measured against Round 1. This is a separate registered comparison (H2);
        it does not pick a "best" model.
      </p>
      <IntervalChart
        rows={rows}
        refs={[{ x: s.gates.min_lift, label: `needed: ${signedPct(s.gates.min_lift)}` }]}
        valueTitle="Less error than Round 1"
        label={`${t.short}: prediction error saved by each learning method on all inputs, against Round 1`}
      />
    </div>
  );
}

function Drivers({ t }: { t: ResearchTarget }) {
  const rows = t.drivers
    .filter((d) => d.share !== null)
    .slice(0, 10)
    .map((d) => ({ label: featureLabel(d.feature), value: d.share! }));
  if (rows.length === 0) return null;
  return (
    <div className="card">
      <h2>What the model leaned on</h2>
      <p className="sub">
        Share of the all-inputs model's decisions explained by each input (mean SHAP share, averaged over test years).
        Leaning on an input is not the same as it causing the outcome.
      </p>
      <RankedBars rows={rows} label={`${t.short}: inputs ranked by share of the model's decisions`} format={(v) => `${(v * 100).toFixed(1)}%`} />
    </div>
  );
}

function Gates({ t, s }: { t: ResearchTarget; s: ResearchSummary }) {
  const f = focusRow(t);
  if (!f || f.arm === "r1_full") return null;
  const checks = gateChecks(f, s);
  return (
    <div className="card">
      <h2>The checks, written down before the run</h2>
      <p className="sub">
        For <b>{f.arm_label}</b>. All must pass, together with staying better than the baseline when each company-day
        counts once and when the 10 busiest companies are left out.
      </p>
      <ul className="checks">
        {checks.map((c) => (
          <li key={c.label} className={c.ok ? "ok" : "no"}>
            <span className="check-mark" aria-hidden="true">
              {c.ok ? "✓" : "✕"}
            </span>
            <span className="check-label">{c.label}</span>
            <span className="check-detail">{c.detail}</span>
            <span className="sr-only">{c.ok ? "passed" : "failed"}</span>
          </li>
        ))}
      </ul>
      <p className="muted">Decision as recorded: {t.decision}</p>
    </div>
  );
}

function ForwardCard({ f, t }: { f: ForwardStatus; t: ResearchTarget | undefined }) {
  const pct = Math.round(forwardProgress(f) * 100);
  return (
    <div className="card big-card">
      <div className="card-head">
        <div>
          <h2>{t?.short ?? f.model_id}</h2>
          <p className="sub">
            <code>{f.model_id}</code> · frozen model trained on cases up to {dayName(f.trained_through)} ·{" "}
            {count(f.train_rows)} training cases
          </p>
        </div>
        <span className="verdict wait">
          <span aria-hidden="true">◷</span> {f.opened ? "Opened" : "Waiting: results hidden"}
        </span>
      </div>
      <div className="tiles">
        <div className="tile">
          <div className="label">New cases so far</div>
          <div className="value">{count(f.cases)}</div>
          <div className="note">{count(f.issuers)} companies</div>
        </div>
        <div className="tile">
          <div className="label">Outcome window closed</div>
          <div className="value">{count(f.resolved)}</div>
          <div className="note">{f.horizon_days} days after the filing</div>
        </div>
        <div className="tile">
          <div className="label">Of the way to results</div>
          <div className="value">{pct}%</div>
          <div className="note">results after {dayName(f.ready_after)}</div>
        </div>
      </div>
      <ForwardTimeline start={f.lockbox_start} end={f.lockbox_end} ready={f.ready_after} today={f.ledger_date} />
      <ForwardMonths months={forwardMonths(f)} label={`${f.model_id}: new forward cases per month`} />
      <p className="muted">
        The model is checked once, after every case's outcome window has closed. Until then the app counts cases but
        never looks at how they turned out, so the result cannot be steered.
      </p>
    </div>
  );
}

function Limits({ s, forward }: { s: ResearchSummary; forward: ForwardStatus[] }) {
  const passed = s.targets.map(candidateRow).filter((r): r is NonNullable<typeof r> => r !== null);
  const wideEce = passed.filter((r) => r.ece_high !== null && r.ece_high > s.gates.max_ece).length;
  const failed = s.targets.filter((t) => candidateRow(t) === null);
  // The current frozen models' window began before they were frozen (12 Dec 2026).
  const earlyWindow = forward.some((f) => f.lockbox_start < "2026-12-12" && f.method === "model_method@3");
  return (
    <div className="card limits">
      <h2>What these numbers do not show</h2>
      <ul>
        <li>
          They measure how well filings predicted <b>later filings</b> (another insider buying, a planned sale being
          carried out). They say nothing about share prices or returns, and they are not advice.
        </li>
        <li>
          Cases are not independent. The ranges allow for months and companies that repeat, but not for the same
          person appearing at several companies, so they may be too narrow. More resampling draws do not add evidence.
        </li>
        {wideEce > 0 && (
          <li>
            Calibration passes on its point figure, but the 95% range{wideEce > 1 ? "s" : ""} for {wideEce} of the{" "}
            {passed.length} passing model{passed.length > 1 ? "s" : ""} reach{wideEce > 1 ? "" : "es"} above the{" "}
            {s.gates.max_ece.toFixed(2)} limit.
          </li>
        )}
        {earlyWindow && (() => {
          const early = forward.find((m) => m.method === "model_method@3") ?? forward[0]!;
          return (
            <li>
              The forward check is not yet a clean test: its window began on {dayName(early.lockbox_start)}, before
              the models were frozen on 12 Dec 2026; predictions are not yet logged as each case arrives; and there is no
              measured allowance for filings that reach the SEC late. A new registered version must fix these before a
              forward result can count.
            </li>
          );
        })()}
        {failed.map((t) => (
          <li key={t.target}>
            {t.short}: no feature set passed the registered checks.
          </li>
        ))}
      </ul>
      <p className="muted">
        Study <code>{s.study}</code> · spec <code>{s.spec_sha256?.slice(0, 12)}</code> · run{" "}
        {s.started?.slice(0, 10)} on {s.hardware} · {count(s.draws ?? 0)} resampling draws
      </p>
    </div>
  );
}

function Body({ s, forward }: { s: ResearchSummary | null; forward: ForwardStatus[] }) {
  const [pick, setPick] = useState(0);
  if (!s) {
    return (
      <div className="card empty">
        No research summary yet. Run <code>python -m oe_research ui-summary</code> in <code>research/</code> after a
        study, then reload.
      </div>
    );
  }
  const t = s.targets[Math.min(pick, s.targets.length - 1)];
  return (
    <>
      <section className="research-hero">
        <h2 className="research-hero-title">Can SEC filings alone tell us what insiders do next?</h2>
        <p className="intro">
          Three questions, each tested on years the models had never seen. Pick one to see the evidence.
        </p>
        <div className="qcards">
          {s.targets.map((x, i) => (
            <QuestionCard key={x.target} t={x} selected={i === pick} onPick={() => setPick(i)} />
          ))}
        </div>
      </section>

      {t && (
        <section aria-labelledby="wf-title">
          <h2 className="section-heading" id="wf-title">
            1 · Evidence from past years{" "}
            <span className="muted">
              ({t.short}, {t.first_year}–{t.last_year})
            </span>
          </h2>
          <p className="lead">{headline(t)}</p>
          <FeatureSets t={t} s={s} />
          <div className="grid2">
            <Years t={t} />
            <Calibration t={t} s={s} />
          </div>
          <div className="grid2">
            <Gates t={t} s={s} />
            <Drivers t={t} />
          </div>
          <Learners t={t} s={s} />
          <p className="muted">
            {count(t.scored_rows ?? 0)} cases were scored in test years ({count(t.scored_positives ?? 0)} where it
            happened), out of {count(t.export_rows ?? 0)} exported. Ranges: {rangeText(focusRow(t)?.vs_base?.low, focusRow(t)?.vs_base?.high)} for the
            highlighted row against the baseline, i.e. {lessError(focusRow(t)?.vs_base?.skill)}.
          </p>
        </section>
      )}

      <section aria-labelledby="fw-title">
        <h2 className="section-heading" id="fw-title">
          2 · The forward check <span className="muted">(new filings, not yet scored)</span>
        </h2>
        <p className="lead">
          The two models that passed are frozen and wait for filings that did not exist when they were trained.
        </p>
        {forward.length === 0 ? (
          <div className="card empty">
            No forward status yet. Run <code>oe model-scorecard &lt;name&gt;</code> for each frozen model.
          </div>
        ) : (
          forward.map((f) => (
            <ForwardCard key={f.model_id} f={f} t={s.targets.find((x) => f.model_id.startsWith(`insider.${x.target}`))} />
          ))
        )}
      </section>

      <Limits s={s} forward={forward} />
    </>
  );
}

export function Research() {
  const state = useAsync((sig) => getResearch(sig), []);
  return (
    <>
      <ResearchTabs current="/research" />
      <Loaded state={state}>{(d) => <Body s={d.study} forward={d.forward} />}</Loaded>
    </>
  );
}
