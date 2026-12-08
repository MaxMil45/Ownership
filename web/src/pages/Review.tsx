import { useState } from "react";
import { getReview, type ReviewCandidate, type ReviewDecision, type ReviewItem } from "../api";
import { count } from "../format";
import { hashFor, navigate, type Route } from "../router";
import {
  CORRECTIONS_FILE,
  afterSaving,
  correctionLine,
  isLookupKey,
  lineProblem,
  ruleLabel,
  type Action,
} from "../reviewText";
import { ExternalLink, Loaded } from "../ui";
import { useAsync } from "../useAsync";

const PAGE = 10;
const REVIEWER_KEY = "oe.reviewer";

const today = () => new Date().toISOString().slice(0, 10);

function loadReviewer(): string {
  try {
    return localStorage.getItem(REVIEWER_KEY) ?? "";
  } catch {
    return "";
  }
}

function Candidate({
  c,
  chosen,
  onPick,
}: {
  c: ReviewCandidate;
  chosen: Action | null;
  onPick: (a: Action) => void;
}) {
  const years =
    c.first_on && c.last_on ? `${c.first_on.slice(0, 4)}–${c.last_on.slice(0, 4)}` : "dates unknown";
  return (
    <li className={chosen ? `candidate chosen-${chosen}` : "candidate"}>
      <div>
        <a href={hashFor("/lookup", { name: c.name, key: c.anchor })}>{c.name}</a>{" "}
        <span className="muted">
          {c.anchor} · {c.kind} · {count(c.filings)} filing{c.filings === 1 ? "" : "s"} · {years}
        </span>
        {c.detail && <div className="muted candidate-detail">{c.detail}</div>}
      </div>
      <div className="actions">
        <button type="button" aria-pressed={chosen === "link"} onClick={() => onPick("link")}>
          This is the one
        </button>
        <button type="button" aria-pressed={chosen === "split"} onClick={() => onPick("split")}>
          Not this one
        </button>
      </div>
    </li>
  );
}

function Decision({
  item,
  c,
  action,
}: {
  item: ReviewItem;
  c: ReviewCandidate;
  action: Action;
}) {
  const [proof, setProof] = useState(item.accession ?? "");
  const [reviewer, setReviewer] = useState(loadReviewer);
  const [note, setNote] = useState("");
  const [copied, setCopied] = useState(false);
  const input = {
    action,
    identity: item.identity,
    anchor: c.anchor,
    proof,
    reviewer,
    date: today(),
    note,
  };
  const problem = lineProblem(input);
  const line = correctionLine(input);

  const copy = async () => {
    try {
      localStorage.setItem(REVIEWER_KEY, reviewer);
      await navigator.clipboard.writeText(line);
      setCopied(true);
    } catch {
      setCopied(false);
    }
  };

  return (
    <div className="decision">
      <p>
        {action === "link"
          ? `Say that ${item.subject} is ${c.name}.`
          : `Say that ${item.subject} is not ${c.name}.`}{" "}
        <span className="muted">Nothing changes until the line is in the file and the registry is rebuilt.</span>
      </p>
      <label>
        Proof (the filing that shows it)
        <input
          type="text"
          value={proof}
          onChange={(e) => {
            setProof(e.target.value);
            setCopied(false);
          }}
          spellCheck={false}
        />
      </label>
      <label>
        Reviewed by
        <input
          type="text"
          value={reviewer}
          onChange={(e) => {
            setReviewer(e.target.value);
            setCopied(false);
          }}
        />
      </label>
      <label>
        Note (why)
        <input
          type="text"
          value={note}
          onChange={(e) => {
            setNote(e.target.value);
            setCopied(false);
          }}
        />
      </label>
      {problem ? (
        <div className="notice">{problem}</div>
      ) : (
        <>
          <pre className="line">{line}</pre>
          <button type="button" className="primary" onClick={copy}>
            {copied ? "Copied" : "Copy the line"}
          </button>
          <p className="muted">
            Add it as a new line at the end of <code>{CORRECTIONS_FILE}</code>, then run{" "}
            <code>{afterSaving(item.rule, action)}</code>.
          </p>
        </>
      )}
    </div>
  );
}

function ReviewCard({ item }: { item: ReviewItem }) {
  const [pick, setPick] = useState<{ anchor: string; action: Action } | null>(null);
  const chosen = item.candidates.find((c) => c.anchor === pick?.anchor);
  return (
    <div className="card review-item">
      <h3>
        {isLookupKey(item.identity) ? (
          <a href={hashFor("/lookup", { name: item.subject, key: item.identity })}>{item.subject}</a>
        ) : (
          item.subject
        )}
      </h3>
      <div className="sub">
        {item.context} · <span title={item.identity}>{ruleLabel(item.rule)}</span>
      </div>
      <p>{item.note}</p>
      {item.url && (
        <p>
          <ExternalLink url={item.url}>The filing that names it</ExternalLink>
          {item.accession ? <span className="muted"> ({item.accession})</span> : null}
        </p>
      )}
      <ul className="candidates">
        {item.candidates.map((c) => (
          <Candidate
            key={c.investor_id}
            c={c}
            chosen={pick?.anchor === c.anchor ? pick.action : null}
            onPick={(action) =>
              setPick(pick?.anchor === c.anchor && pick.action === action ? null : { anchor: c.anchor, action })
            }
          />
        ))}
      </ul>
      {chosen && pick && <Decision key={`${chosen.anchor}-${pick.action}`} item={item} c={chosen} action={pick.action} />}
    </div>
  );
}

function IdentityRef({ identity, name }: { identity: string; name: string }) {
  if (isLookupKey(identity)) {
    return (
      <a href={hashFor("/lookup", { name, key: identity })} title={identity}>
        {name}
      </a>
    );
  }
  return <span title={identity}>{name}</span>;
}

function DecisionHistory({ history, total }: { history: ReviewDecision[]; total: number }) {
  const heading =
    total > history.length
      ? `Past decisions (latest ${count(history.length)} of ${count(total)})`
      : `Past decisions (${count(total)})`;
  return (
    <section className="card review-history">
      <h3>{heading}</h3>
      {history.length === 0 ? (
        <p className="muted">
          No reviewed decisions recorded yet. Lines added to <code>{CORRECTIONS_FILE}</code> appear here after{" "}
          <code>oe registry-build</code>.
        </p>
      ) : (
        <ul className="history-list">
          {history.map((d, idx) => (
            <li key={`${d.decided_on}-${d.action}-${d.identity_a}-${d.identity_b}-${idx}`} className={d.applied ? "" : "unapplied"}>
              <div className="history-head">
                <span className={`tag action-${d.action}`}>{d.action}</span>
                <IdentityRef identity={d.identity_a} name={d.name_a} />
                <span className="muted">{d.action === "link" ? "is" : "is not"}</span>
                <IdentityRef identity={d.identity_b} name={d.name_b} />
                {!d.applied && <span className="tag warn">not applied: {d.outcome}</span>}
              </div>
              <div className="muted history-meta">
                {d.decided_on} · {d.reviewer}
                {d.proof_url ? (
                  <>
                    {" · "}
                    <ExternalLink url={d.proof_url}>{d.proof}</ExternalLink>
                  </>
                ) : (
                  <> · {d.proof}</>
                )}
                {d.note ? <> · {d.note}</> : null}
              </div>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

/**
 * The questions the registry would not answer by itself. The page only reads: a decision is a
 * line the reviewer saves in registry/corrections.tsv (with a filing as proof) and the next
 * registry build applies, so every decision is in the repository and can be reviewed like code.
 */
export function Review({ route }: { route: Route }) {
  const rule = route.params.rule ?? "";
  const page = Math.max(0, Number.parseInt(route.params.page ?? "0", 10) || 0);
  const state = useAsync((s) => getReview(rule, PAGE, page * PAGE, s), [rule, page]);
  const go = (r: string, p: number) => navigate("/review", { rule: r || undefined, page: p ? String(p) : undefined });

  return (
    <Loaded state={state}>
      {(r) => (
        <>
          <p className="sub">
            {count(r.total)} open question{r.total === 1 ? "" : "s"}
            {r.built_at ? ` · registry built ${r.built_at.slice(0, 16).replace("T", " ")}` : ""}
            {r.corrections_applied > 0 ? ` · ${count(r.corrections_applied)} reviewed correction(s) applied` : ""}
          </p>
          {r.rules.length > 1 && (
            <div className="filters">
              <button type="button" aria-pressed={rule === ""} onClick={() => go("", 0)}>
                All
              </button>
              {r.rules.map((x) => (
                <button key={x.rule} type="button" aria-pressed={rule === x.rule} onClick={() => go(x.rule, 0)}>
                  {ruleLabel(x.rule)} ({count(x.open)})
                </button>
              ))}
            </div>
          )}
          {r.total === 0 && (
            <div className="card">
              Nothing waits for review. Questions appear when a name fits several investors or needs a human check;
              the registry never guesses between them.
            </div>
          )}
          {r.items.map((i) => (
            <ReviewCard key={i.id} item={i} />
          ))}
          {r.total > PAGE && (
            <div className="pager">
              <button type="button" disabled={page === 0} onClick={() => go(rule, page - 1)}>
                Previous
              </button>
              <span className="muted" aria-live="polite">
                {page * PAGE + 1}–{Math.min(r.total, page * PAGE + r.items.length)} of {count(r.total)}
              </span>
              <button type="button" disabled={(page + 1) * PAGE >= r.total} onClick={() => go(rule, page + 1)}>
                Next
              </button>
            </div>
          )}
          <DecisionHistory history={r.history} total={r.history_total} />
        </>
      )}
    </Loaded>
  );
}
