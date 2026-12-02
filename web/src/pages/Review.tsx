import { useState } from "react";
import { getReview, type ReviewCandidate, type ReviewItem } from "../api";
import { count } from "../format";
import { hashFor, navigate, type Route } from "../router";
import {
  CORRECTIONS_FILE,
  afterSaving,
  correctionLine,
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
      <h3>{item.subject}</h3>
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
              Nothing waits for review. Questions appear when a name fits several investors; the registry never
              guesses between them.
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
              <span className="muted">
                {page * PAGE + 1}–{Math.min(r.total, page * PAGE + r.items.length)} of {count(r.total)}
              </span>
              <button type="button" disabled={(page + 1) * PAGE >= r.total} onClick={() => go(rule, page + 1)}>
                Next
              </button>
            </div>
          )}
        </>
      )}
    </Loaded>
  );
}
