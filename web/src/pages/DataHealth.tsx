import { getSources, type SourcesResponse } from "../api";
import { count } from "../format";
import { ageText, behindReason, stateLabel, summarize, utcText } from "../healthText";
import { Loaded } from "../ui";
import { useAsync } from "../useAsync";

function Sources({ h }: { h: SourcesResponse }) {
  const sum = summarize(h);
  return (
    <>
      {sum.note ? (
        <div className="notice" role="status">
          Needs attention: {sum.note}. Every page shows data only up to the dates below.
        </div>
      ) : (
        <p className="muted" role="status">
          Every filing source is as recent as it usually is, and every view was built after its newest data.
        </p>
      )}
      <section className="card">
        <h2>Sources</h2>
        <p className="muted">
          "Newest" is the US Eastern date the newest item became public. Each source is late in its own way, written under
          its name; a 13F position, for example, is a snapshot from the end of a quarter, filed up to 45 days later.
        </p>
        <table className="health">
          <caption className="sr-only">Each source: state, newest item, age, items loaded, and when it was loaded</caption>
          <thead>
            <tr>
              <th scope="col">Source</th>
              <th scope="col">State</th>
              <th scope="col">Newest</th>
              <th scope="col">Age</th>
              <th scope="col" className="num">
                Items
              </th>
              <th scope="col">Since</th>
              <th scope="col">Loaded</th>
            </tr>
          </thead>
          <tbody>
            {h.sources.map((s) => {
              const reason = behindReason(s);
              return (
                <tr key={s.key}>
                  <th scope="row">
                    {s.label}
                    <div className="muted small">{s.lag}</div>
                    <div className="muted small">{s.coverage}</div>
                    {s.detail && <div className="small">{s.detail}</div>}
                    {reason && <div className="small warn-text">{reason}</div>}
                  </th>
                  <td>
                    <span className={s.state === "current" ? "tag" : "tag warn"}>{stateLabel(s)}</span>
                  </td>
                  <td>{s.latest ?? "–"}</td>
                  <td>
                    {ageText(s.days_behind)}
                    {s.state !== "empty" && <div className="muted small">usual: up to {s.expect_days} days</div>}
                  </td>
                  <td className="num">{count(s.rows)}</td>
                  <td>{s.earliest ?? "–"}</td>
                  <td>{utcText(s.loaded_at)}</td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </section>
      <section className="card">
        <h2>Views built from the data</h2>
        <p className="muted">
          Events, the investor registry and the history pages are worked out from the loaded filings by a command. A view
          built before the newest data was loaded leaves that data out until it is rebuilt (scripts/update.ps1 runs all
          three).
        </p>
        <table className="health">
          <caption className="sr-only">Each derived view: when it was built, its newest input, and whether to rebuild it</caption>
          <thead>
            <tr>
              <th scope="col">View</th>
              <th scope="col">State</th>
              <th scope="col">Built</th>
              <th scope="col">Newest data it reads</th>
            </tr>
          </thead>
          <tbody>
            {h.builds.map((b) => (
              <tr key={b.key}>
                <th scope="row">{b.label}</th>
                <td>
                  {b.outdated ? (
                    <>
                      <span className="tag warn">Rebuild</span>
                      <div className="small">
                        run <code>{b.command}</code>
                      </div>
                    </>
                  ) : (
                    <span className="tag">Up to date</span>
                  )}
                </td>
                <td>{utcText(b.built_at)}</td>
                <td>{utcText(b.newest_input)}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </section>
      <p className="muted small">
        Checked {utcText(h.checked_at)} (worked out again every 10 minutes). The same figures in a terminal:{" "}
        <code>oe data-health</code>.
      </p>
    </>
  );
}

export function DataHealth() {
  const state = useAsync((s) => getSources(s), []);
  return <Loaded state={state}>{(h) => <Sources h={h} />}</Loaded>;
}
