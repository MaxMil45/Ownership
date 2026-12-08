import { getEvents, getOfficialTrades, type CountsResponse, type EventItem, type OfficialTrade } from "./api";
import {
  cleanTicker,
  CONGRESS_COLOR,
  GROUPS,
  HISTORY_WEEKS,
  isRoutine,
  latestReported,
  topItems,
  usualText,
  weekCounts,
  WEEK,
  type Group,
  type WeekCounts,
} from "./digestText";
import { Name } from "./EventList";
import { count, daysBefore, money, percent, ruleLabel } from "./format";
import { rangeLabel, sideLabel } from "./pages/Congress";
import { hashFor } from "./router";
import { Loaded } from "./ui";
import { useAsync } from "./useAsync";

/** "5 Dec", "28 Nov" for the week labels. */
function shortDay(day: string): string {
  const d = new Date(`${day}T00:00:00Z`);
  return d.toLocaleDateString("en-GB", { day: "numeric", month: "short", timeZone: "UTC" });
}

/** "Fri 5 Dec 2026". */
export function longDay(day: string): string {
  const d = new Date(`${day}T00:00:00Z`);
  return d.toLocaleDateString("en-GB", {
    weekday: "short",
    day: "numeric",
    month: "short",
    year: "numeric",
    timeZone: "UTC",
  });
}

/** One bar per week; this week in the group's color, earlier weeks recessive. */
function Spark({ w, color, label }: { w: WeekCounts; color: string; label: string }) {
  const width = 156;
  const height = 34;
  const gap = 2;
  const bw = (width - gap * (w.weeks.length - 1)) / w.weeks.length;
  const max = Math.max(1, ...w.weeks.map((x) => x.events));
  return (
    <svg
      className="spark"
      viewBox={`0 0 ${width} ${height}`}
      width={width}
      height={height}
      role="img"
      aria-label={`${label}, events per week for the last ${w.weeks.length} weeks: ${w.weeks
        .map((x) => x.events)
        .join(", ")}`}
    >
      <line x1={0} x2={width} y1={height - 0.5} y2={height - 0.5} className="spark-base" />
      {w.weeks.map((x, i) => {
        const h = x.events === 0 ? 0 : Math.max(2, (x.events / max) * (height - 2));
        const last = i === w.weeks.length - 1;
        return (
          <g key={x.to}>
            <title>
              {shortDay(x.from)} – {shortDay(x.to)}: {count(x.events)}
            </title>
            {/* Hit target: the whole column, not only the bar. */}
            <rect x={i * (bw + gap)} y={0} width={bw} height={height} fill="transparent" />
            <rect
              x={i * (bw + gap)}
              y={height - h}
              width={bw}
              height={h}
              rx={Math.min(2, bw / 2)}
              fill={last ? color : "var(--axis)"}
            />
          </g>
        );
      })}
    </svg>
  );
}

function itemAmount(e: EventItem): string {
  if (e.amount_usd !== null) return money(e.amount_usd);
  if (e.percent !== null) return percent(e.percent);
  return "";
}

function Item({ e }: { e: EventItem }) {
  const who = e.people[0]?.name;
  const ticker = cleanTicker(e.ticker);
  const target = e.issuer_cik !== null ? hashFor("/company", { cik: String(e.issuer_cik) }) : null;
  // Some events carry only a ticker: then the ticker is the link, not repeated as a name.
  const name =
    e.issuer_name ?? (ticker ? null : e.issuer_cik !== null ? `SEC company ${e.issuer_cik}` : e.headline);
  const tickerMark = ticker && <span className="ticker">{ticker}</span>;
  return (
    <li>
      <span className="item-what">
        {target && !name ? <a href={target}>{tickerMark}</a> : tickerMark}
        {name && (target ? (
          <a href={target}>
            <Name name={name} />
          </a>
        ) : (
          <Name name={name} />
        ))}
        <span className="item-who">
          {ruleLabel(e.rule_id)}
          {who ? (
            <>
              {" · "}
              <Name name={who} />
              {e.people.length > 1 ? ` +${e.people.length - 1}` : ""}
            </>
          ) : null}
          {isRoutine(e) ? " · routine" : ""}
        </span>
      </span>
      <span className="item-amount">{itemAmount(e)}</span>
    </li>
  );
}

function GroupCard({ group, counts, through }: { group: Group; counts: CountsResponse; through: string }) {
  const w = weekCounts(counts, group, through);
  const from = daysBefore(through, (group.itemDays ?? WEEK) - 1);
  const items = useAsync(
    async (signal) => {
      const lists = await Promise.all(
        group.families.map((rule) =>
          getEvents({ rule, since: from, until: through, sort: group.sort, limit: 3 }, signal).then((r) => r.events),
        ),
      );
      return topItems(lists, group.sort, 3);
    },
    [group.id, from, through],
  );
  return (
    <section className="digest-card" style={{ borderTopColor: group.color }}>
      <header>
        <h3>{group.title}</h3>
        <p className="digest-q">{group.question}</p>
      </header>
      <div className="digest-count">
        <div>
          <span className="digest-n">{count(w.thisWeek)}</span> this week
          <div className="digest-usual">{usualText(w.usual)}</div>
        </div>
        <Spark w={w} color={group.color} label={group.title} />
      </div>
      {group.note && <p className="digest-note">{group.note}</p>}
      <Loaded state={items}>
        {(list) =>
          list.length === 0 ? (
            <p className="muted digest-none">{group.itemDays
                ? `None in the last ${Math.round(group.itemDays / 7)} weeks on this computer.`
                : "None this week."}</p>
          ) : (
            <>
              <p className="digest-sub">
                {group.sort === "largest" ? "Largest" : "Latest"}{" "}
                {group.itemDays ? `in the last ${Math.round(group.itemDays / 7)} weeks` : "this week"}
              </p>
              <ul className="digest-items">
                {list.map((e) => (
                  <Item key={e.key} e={e} />
                ))}
              </ul>
            </>
          )
        }
      </Loaded>
      <a className="digest-all" href={group.href}>
        See all →
      </a>
    </section>
  );
}

function TradeItem({ t }: { t: OfficialTrade }) {
  const ticker = cleanTicker(t.ticker);
  const side = sideLabel(t.tx_type);
  return (
    <li>
      <span className="item-what">
        {ticker && <span className="ticker">{ticker}</span>}
        <span>{t.asset.length > 48 ? `${t.asset.slice(0, 46)}…` : t.asset}</span>
        <span className="item-who">
          <span className={t.tx_type === "P" ? "buy-text" : t.tx_type.startsWith("S") ? "sell-text" : ""}>
            {side}
          </span>
          {" · "}
          <a href={hashFor("/congress", { bioguide: t.bioguide ?? undefined })}>{t.member}</a>
          {t.tx_date ? ` · traded ${shortDay(t.tx_date)}` : ""}
          {t.filed_on ? `, reported ${shortDay(t.filed_on)}` : ""}
        </span>
      </span>
      <span className="item-amount">{rangeLabel(t.amount_min, t.amount_max, t.amount)}</span>
    </li>
  );
}

function CongressCard({ through }: { through: string }) {
  // Trades of the last 120 days, newest report first (recent trades are still being reported).
  const trades = useAsync(
    (s) =>
      getOfficialTrades({ since: daysBefore(through, 120), limit: 500 }, s).then((r) =>
        latestReported(r.trades, through, 3),
      ),
    [through],
  );
  return (
    <section className="digest-card" style={{ borderTopColor: CONGRESS_COLOR }}>
      <header>
        <h3>Members of Congress</h3>
        <p className="digest-q">The latest trades House members reported</p>
      </header>
      <p className="digest-note">
        Members have up to 45 days to report, so recent weeks fill in later; amounts are ranges.
      </p>
      <Loaded state={trades}>
        {(r) =>
          r.length === 0 ? (
            <p className="muted digest-none">No House reports in the last 120 days.</p>
          ) : (
            <>
              <p className="digest-sub">Latest reported</p>
              <ul className="digest-items">
                {r.map((t) => (
                  <TradeItem key={`${t.doc_id}-${t.line_no}`} t={t} />
                ))}
              </ul>
            </>
          )
        }
      </Loaded>
      <a className="digest-all" href="#/congress">
        See all →
      </a>
    </section>
  );
}

/** What each kind of filing did in the last week of data, against its usual week. */
export function Digest({ counts, through }: { counts: CountsResponse; through: string }) {
  return (
    <>
      <div className="digest-head">
        <h2>
          The last 7 days: {shortDay(daysBefore(through, WEEK - 1))} – {shortDay(through)} {through.slice(0, 4)}
        </h2>
        <p className="muted">
          Up to the newest event on this computer. Each kind is compared with its median week over the{" "}
          {HISTORY_WEEKS} weeks before; the bars are events per week, the last {WEEK} days in color.
        </p>
      </div>
      <div className="digest">
        {GROUPS.map((g) => (
          <GroupCard key={g.id} group={g} counts={counts} through={through} />
        ))}
        <CongressCard through={through} />
      </div>
    </>
  );
}
