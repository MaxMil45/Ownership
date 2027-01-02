// Typed client for the `oe serve` API (docs/how-to-run.md, "The local API").
//
// Two ways to reach it:
// * served: the built app comes from `oe serve` itself (scripts/start.ps1).
//   Requests go to the same address and carry the HttpOnly cookie the login
//   link set; no token is ever seen by this code.
// * development (`npm run dev`): the API is another origin; the token and
//   address live in this browser's localStorage (Settings page).

/** True for the built app that `oe serve` hosts. */
export const SERVED = !import.meta.env.DEV;

import type { Mark } from "./insights";

export interface Settings {
  baseUrl: string;
  token: string;
}

export const DEFAULT_BASE_URL = "http://127.0.0.1:8730";
const KEY = "oe-settings";

export function loadSettings(): Settings {
  try {
    const raw = localStorage.getItem(KEY);
    if (raw) {
      const s = JSON.parse(raw) as Partial<Settings>;
      return {
        baseUrl: typeof s.baseUrl === "string" && s.baseUrl ? s.baseUrl : DEFAULT_BASE_URL,
        token: typeof s.token === "string" ? s.token : "",
      };
    }
  } catch {
    // fall through to the defaults
  }
  return { baseUrl: DEFAULT_BASE_URL, token: "" };
}

export function saveSettings(s: Settings): void {
  localStorage.setItem(KEY, JSON.stringify(s));
  window.dispatchEvent(new Event("oe-settings"));
}

export class ApiError extends Error {
  constructor(
    public readonly status: number,
    message: string,
  ) {
    super(message);
    this.name = "ApiError";
  }
}

// ---- response types (field names are the API's) --------------------------

export interface EventItem {
  key: string;
  rule_id: string;
  known_on: string | null;
  issuer_cik: number | null;
  issuer_name: string | null;
  ticker: string | null;
  headline: string;
  details: string[];
  people: { cik: number | null; name: string; investor_id?: string | null }[];
  receipts: { accession: string; form: string | null; url: string }[];
  text: string;
  amount_usd: number | null;
  percent: number | null;
}

export interface EventsResponse {
  total: number;
  limit: number;
  offset: number;
  built_at: string | null;
  events: EventItem[];
}

export interface CountsResponse {
  counts: { day: string; rule_id: string; events: number }[];
}

export interface FlowResponse {
  days: { day: string; buy_value: number; buys: number; sell_value: number; sells: number }[];
  implausible_rows_left_out: number;
}

/** One ledger row with its receipt (`GET /v1/company/as-of`). */
export interface AsOfRow {
  id: number;
  accession: string;
  row: number;
  owner_cik: number;
  owner_name: string | null;
  derivative: boolean;
  transaction_date: string;
  code: string;
  shares: number | null;
  price: number | null;
  acquired_disposed: string | null;
  shares_after: number | null;
  direct_indirect: string | null;
  form_type: string;
  /** SEC acceptance, UTC. */
  known_at: string;
  receipt: Receipt;
}

export interface HoldingPoint {
  shares: number;
  transaction_date: string;
  receipt: Receipt;
}

export interface StakePoint {
  holder_name: string;
  holder_cik: number | null;
  reporting_persons: number;
  submission_type: string;
  schedule: string;
  class_title: string;
  event_date: string | null;
  shares: number | null;
  percent: number | null;
  days_after_event: number | null;
  receipt: Receipt;
}

export interface StakeChange {
  holder_name: string;
  holder_cik: number | null;
  kind: "new" | "exited" | "changed";
  then: StakePoint | null;
  now: StakePoint;
}

export interface StakeComparison {
  coverage_from: string;
  then_total: number;
  then: StakePoint[];
  exited_then: number;
  changes_total: number;
  changes: StakeChange[];
  unchanged: number;
  undated_after: number;
}

export interface AsOfResponse {
  cik: number;
  as_of: string;
  window_from: string;
  cutoff: string;
  then_total: number;
  then: AsOfRow[];
  late_total: number;
  late: AsOfRow[];
  corrections_total: number;
  corrections: { before: AsOfRow; after: AsOfRow; changed: string[] }[];
  restated_unchanged: number;
  holdings_total: number;
  holdings: {
    owner_cik: number;
    owner_name: string | null;
    direct_indirect: string | null;
    then: HoldingPoint | null;
    now: HoldingPoint | null;
  }[];
  holdings_same: number;
  held_back_total: number;
  held_back: { amendment: Receipt; original_accession: string | null; outcome: string; reason: string }[];
  stakes: StakeComparison;
  list_cap: number;
}

export interface LinkedRow {
  row: AsOfRow;
  changed: string[];
}

export interface AmendmentRef {
  amendment: Receipt;
  form_type: string;
  original_accession: string | null;
  replaces_accession: string | null;
  outcome: "loaded" | "held_back" | "ambiguous" | string;
  reason: string;
}

export interface VersionRef {
  receipt: Receipt;
  form_type: string;
  accepted_time_et: string | null;
}

export interface RowChange {
  before: AsOfRow;
  after: AsOfRow;
  changed: string[];
}

export interface AmendmentComparison {
  earlier: VersionRef;
  later: VersionRef;
  reason: string;
  changed: RowChange[];
  unchanged: number;
  added: AsOfRow[];
  not_repeated: AsOfRow[];
}

/** One filing as the database holds it (`GET /v1/filing`). */
export interface FilingResponse {
  accession: string;
  form_type: string;
  kind: "ownership" | "form144" | "schedule13" | "contest" | "item408" | "13f" | "other";
  filer_cik: number;
  accepted_at: string | null;
  accepted_time_et: string | null;
  known_on: string;
  filing_date_only: boolean;
  source: "xml" | "bulk" | "13f" | string;
  source_url: string;
  fetched_at: string | null;
  raw_sha256: string | null;
  url: string;
  issuer_cik: number | null;
  issuer_name: string | null;
  ticker: string | null;
  owners: { cik: number; name: string; roles: string }[];
  rows: { row: AsOfRow; replaces: LinkedRow | null; replaced_by: LinkedRow | null }[];
  held_rows: AsOfRow[];
  amends: AmendmentRef | null;
  amended_by: AmendmentRef[];
  comparisons: AmendmentComparison[];
  sections: { title: string; columns: string[]; rows: string[][] }[];
  events: { key: string; rule_id: string; known_on: string | null; headline: string }[];
}

/** One source's freshness (`GET /v1/sources`). */
export interface SourceHealth {
  key: string;
  label: string;
  rows: number;
  earliest: string | null;
  latest: string | null;
  loaded_at: string | null;
  expect_days: number;
  state: "current" | "behind" | "empty";
  days_behind: number | null;
  detail: string | null;
  lag: string;
  coverage: string;
}

/** One derived view's build time against its newest input. */
export interface BuildHealth {
  key: string;
  label: string;
  built_at: string | null;
  newest_input: string | null;
  outdated: boolean;
  command: string;
}

export interface SourcesResponse {
  today: string;
  checked_at: string;
  sources: SourceHealth[];
  builds: BuildHealth[];
}

export interface StatusResponse {
  filings: number;
  bulk_filings: number;
  transactions: number;
  transactions_known_now: number;
  form144_notices: number;
  schedule13_filings: number;
  contest_filings: number;
  trading_arrangements: number;
  earliest_accepted: string | null;
  latest_accepted: string | null;
  migrations: string[];
}

export interface Receipt {
  accession: string;
  url: string;
  known_on: string;
  filing_date_only: boolean;
}

export interface RelationshipSummary {
  total: number;
  reports_for: number;
  reported_by: number;
  group_member: number;
  joint_filer: number;
  co_reporter: number;
  parent_name: string | null;
}

export interface Candidate {
  key: string;
  investor_id?: string | null;
  investor_kind?: string | null;
  redirected_from?: string | null;
  linked_keys?: string[];
  linked_total?: number;
  display_name: string;
  kinds: string[];
  other_names: string[];
  filings: number;
  first_on: string | null;
  last_on: string | null;
  exact: boolean;
  roles: {
    issuer_cik: number;
    issuer_name: string;
    ticker: string | null;
    director: boolean;
    officer: boolean;
    ten_percent_owner: boolean;
    other: boolean;
    titles: string[];
    first_on: string;
    last_on: string;
    filings: number;
  }[];
  trades: {
    transaction_date: string;
    code: string;
    shares: number | null;
    price: number | null;
    value: number | null;
    issuer_name: string;
    ticker: string | null;
    receipt: Receipt;
  }[];
  holdings: {
    issuer_cik: number;
    issuer_name: string;
    class_title: string;
    submission_type: string;
    percent: number | null;
    receipt: Receipt;
  }[];
  contests: { subject_name: string; form: string; receipt: Receipt }[];
  official: {
    bioguide: string;
    name: string;
    terms: string[];
    committees: { name: string; title: string | null; as_of: string }[];
    reports: number;
    scanned_reports: number;
    first_filed: string | null;
    last_filed: string | null;
    recent_reports: { filed_on: string; doc_id: string; scanned: boolean; url: string }[];
    use_limits: string;
  } | null;
  /** A 13F fund manager: their latest quarter. */
  fund?: {
    cik?: number;
    latest_period: string;
    latest_filed_on: string;
    positions: number;
    value_usd: number;
  } | null;
  relationships?: RelationshipSummary | null;
}

export interface LookupResponse {
  result: "found" | "needs_a_name" | "too_broad";
  count?: number;
  message: string;
  candidates: Candidate[];
}

export interface CompanyResponse {
  cik: number;
  name: string;
  ticker: string | null;
  /** Earlier names, newest first. */
  former_names?: { name: string; from: string | null; to: string | null }[];
  filings: number;
  first_on: string | null;
  last_on: string | null;
  insiders: {
    owner_cik: number;
    name: string;
    director: boolean;
    officer: boolean;
    ten_percent_owner: boolean;
    other: boolean;
    titles: string[];
    first_on: string;
    last_on: string;
    filings: number;
  }[];
  trades: {
    transaction_date: string;
    code: string;
    owner_name: string;
    shares: number | null;
    price: number | null;
    value: number | null;
    receipt: Receipt;
  }[];
  flow: FlowResponse;
}

export interface CompaniesResponse {
  /** `former_name`: set when the company was found by a name it once had. */
  companies: { cik: number; name: string; ticker: string | null; former_name?: string | null }[];
}

export interface EventFilter {
  since?: string;
  until?: string;
  rule?: string;
  ticker?: string;
  cik?: string;
  investor?: string;
  min_amount?: string;
  q?: string;
  limit?: number;
  offset?: number;
  /** `largest`: largest dollar amount first; default newest first. */
  sort?: "newest" | "largest";
}

// ---- requests -------------------------------------------------------------

/** The query string of `GET /v1/events`: only the filters that are set. */
export function eventsQuery(f: object): string {
  const p = new URLSearchParams();
  for (const [k, v] of Object.entries(f)) {
    if (v === undefined || v === null) continue;
    const text = String(v).trim();
    if (text !== "") p.set(k, text);
  }
  const q = p.toString();
  return q ? `?${q}` : "";
}

/** The address and headers of one API call: same origin and cookie when served, the saved token otherwise. */
function endpoint(path: string, init: RequestInit): { url: string; headers: Record<string, string> } {
  let url: string;
  let headers: Record<string, string> = { ...((init.headers as Record<string, string>) ?? {}) };
  if (SERVED) {
    url = "/v1" + path;
  } else {
    const { baseUrl, token } = loadSettings();
    if (!token) {
      throw new ApiError(0, "No token yet: open Settings and paste the one `oe serve` prints.");
    }
    url = baseUrl.replace(/\/+$/, "") + "/v1" + path;
    headers = { Authorization: `Bearer ${token}`, ...headers };
  }
  return { url, headers };
}

async function request<T>(path: string, init: RequestInit = {}): Promise<T> {
  const { url, headers } = endpoint(path, init);
  let res: Response;
  try {
    res = await fetch(url, { ...init, headers, credentials: "same-origin" });
  } catch (e) {
    if (e instanceof DOMException && e.name === "AbortError") throw e;
    throw new ApiError(
      0,
      SERVED
        ? "Cannot reach oe serve. Is its window still open? Run scripts\\start.ps1 again."
        : "Cannot reach the API. Is `oe serve --allow-origin http://127.0.0.1:5173` running?",
    );
  }
  let body: unknown = null;
  try {
    body = await res.json();
  } catch {
    // not JSON
  }
  if (res.status === 401 && SERVED) {
    throw new ApiError(
      401,
      "This browser is not signed in. Open the link the oe serve window printed (or run scripts\\start.ps1 again).",
    );
  }
  if (!res.ok) {
    const msg =
      body && typeof body === "object" && "error" in body
        ? String((body as { error: unknown }).error)
        : res.statusText;
    throw new ApiError(res.status, msg);
  }
  return body as T;
}

// ---- market-wide insider trades (GET /v1/insider-trades) -------------------

export type InsiderSort = "value" | "filed" | "pct_change";

export interface InsiderTradeFilter {
  since?: string;
  until?: string;
  side?: string;
  /** Comma-separated: ceo, cfo, officer, director, ten_percent. */
  role?: string;
  min_value?: string;
  max_value?: string;
  ticker?: string;
  cik?: string;
  /** `1` leaves out trades the filing marks as Rule 10b5-1 plan trades. */
  exclude_plan?: string;
  sort?: string;
  limit?: number;
  offset?: number;
}

export interface InsiderTrade {
  accession: string;
  filed: string;
  first_trade: string;
  last_trade: string;
  issuer_cik: number;
  issuer_name: string;
  ticker: string | null;
  owner_cik: number;
  owner_name: string;
  investor_id: string | null;
  director: boolean;
  officer: boolean;
  ten_percent_owner: boolean;
  other: boolean;
  title: string | null;
  roles: string[];
  /** `P` (buy) or `S` (sale). */
  code: string;
  shares: number;
  avg_price: number | null;
  value: number | null;
  shares_after: number | null;
  pct_change: number | null;
  /** True: a row ticks the 10b5-1 box; false: the box exists and is not ticked; null: the filing does not say. */
  plan: boolean | null;
  amended: boolean;
  /** Larger than the company's known share count: probably a typo in the filing; its value is left out of sorting. */
  suspect: boolean;
  /** `shares_over_outstanding`, `implausible_rows`, `price_far_from_company`, `price_far_from_market` or `unverifiable_size`. */
  suspect_reason: string | null;
  /** Every reporting owner of the filing; the headline owner (above) first. */
  owners: InsiderOwner[];
  receipt: Receipt;
}

export interface InsiderOwner {
  cik: number;
  name: string;
  investor_id: string | null;
  director: boolean;
  officer: boolean;
  ten_percent_owner: boolean;
  other: boolean;
  title: string | null;
  roles: string[];
}

export interface InsiderTradesResponse {
  total: number;
  limit: number;
  offset: number;
  since: string;
  trades: InsiderTrade[];
}

export const getInsiderTrades = (f: InsiderTradeFilter, signal?: AbortSignal) =>
  request<InsiderTradesResponse>(`/insider-trades${eventsQuery(f)}`, { signal });

/** Downloads the CSV for these filters (at most 10,000 rows) through the same sign-in as every other call. */
export const downloadInsiderCsv = (f: InsiderTradeFilter): Promise<void> =>
  downloadCsv(`/insider-trades.csv${eventsQuery({ ...f, limit: undefined, offset: undefined })}`, "insider-trades.csv");

/** Fetches a CSV of the API with the sign-in of every other call and hands it to the browser to save. */
async function downloadCsv(path: string, filename: string): Promise<void> {
  const { url, headers } = endpoint(path, {});
  let res: Response;
  try {
    res = await fetch(url, { headers, credentials: "same-origin" });
  } catch {
    throw new ApiError(0, "Cannot reach the API.");
  }
  if (!res.ok) {
    let msg = res.statusText;
    try {
      const body = (await res.json()) as { error?: unknown };
      if (body.error) msg = String(body.error);
    } catch {
      // not JSON
    }
    throw new ApiError(res.status, msg);
  }
  const blob = await res.blob();
  const href = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = href;
  a.download = filename;
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(href), 10_000);
}

// ---- the Funds pages (13F managers) -----------------------------------------

export interface ManagerRow {
  cik: number;
  name: string;
  period: string;
  positions: number;
  value_usd: number;
  quarters: number;
}

export interface ManagersResponse {
  period: string | null;
  total: number;
  managers: ManagerRow[];
}

export interface ManagersFilter {
  q?: string;
  sort?: string;
  limit?: number;
  offset?: number;
}

export const getManagers = (f: ManagersFilter, signal?: AbortSignal) =>
  request<ManagersResponse>(`/holdings/managers${eventsQuery(f)}`, { signal });

export type MoveKind = "new" | "added" | "trimmed" | "closed" | "unchanged" | "not_comparable";

export interface CompareRow {
  issuer_cik: number | null;
  issuer_name: string;
  ticker: string | null;
  class_title: string;
  class_before: string | null;
  change: MoveKind;
  shares_from: number | null;
  shares_to: number | null;
  value_from_usd: number | null;
  value_to_usd: number | null;
  value_change_usd: number;
  share_change_pct: number | null;
  split_factor: number | null;
  traded_estimate_usd: number | null;
  matched_by_name: boolean;
}

export interface Comparison {
  cik: number;
  name: string;
  from: string | null;
  to: string | null;
  problem: "one_quarter" | "no_earlier_report" | "no_later_report" | "gap" | "wrong_order" | null;
  missing: string[];
  quarters: { period: string; positions: number; value_usd: number }[];
  splits_unchecked: string[];
  other_lines: number;
  counts: Record<MoveKind, number>;
  unlinked: { positions: number; value_to_usd: number };
  total: number;
  rows: CompareRow[];
}

export interface CompareFilter {
  cik: number;
  from?: string;
  to?: string;
  kind?: string;
  q?: string;
  sort?: string;
  order?: string;
  limit?: number;
  offset?: number;
}

export const getCompare = (f: CompareFilter, signal?: AbortSignal) =>
  request<{ compare: Comparison | null }>(`/holdings/compare${eventsQuery(f)}`, { signal });

/** Every row of the comparison (not just the page shown) as a CSV file. */
export const downloadCompareCsv = (f: CompareFilter): Promise<void> =>
  downloadCsv(`/holdings/compare.csv${eventsQuery({ ...f, limit: undefined, offset: undefined })}`, "fund-compare.csv");

export interface MoveQuarter {
  period: string;
  prev_period: string;
  managers_both: number;
  managers_only_now: number;
  managers_only_prev: number;
  companies: number;
  unlinked_positions: number;
  unlinked_value_usd: number;
  linked_value_usd: number;
  suspect_left_out: number;
  splits: number;
  matched_by_name: number;
}

export interface MovesResponse<Row> {
  quarter: MoveQuarter | null;
  periods: string[];
  total: number;
  rows: Row[];
}

export interface CompanyMoveRow {
  issuer_cik: number;
  issuer_name: string;
  ticker: string | null;
  holders_prev: number;
  holders_now: number;
  new_managers: number;
  added_managers: number;
  trimmed_managers: number;
  closed_managers: number;
  new_value_usd: number;
  added_value_usd: number;
  trimmed_value_usd: number;
  closed_value_usd: number;
  value_usd: number;
  largest: { cik: number; name: string } | null;
  split_adjusted: boolean;
}

export interface PositionMoveRow {
  cik: number;
  manager: string;
  issuer_cik: number;
  issuer_name: string;
  ticker: string | null;
  value_prev_usd: number;
  value_now_usd: number;
  amount_usd: number;
  split_adjusted: boolean;
}

export interface MovesFilter {
  period?: string;
  kind?: string;
  by?: string;
  min_managers?: string;
  min_value?: string;
  limit?: number;
  offset?: number;
}

export const getCompanyMoves = (f: MovesFilter, signal?: AbortSignal) =>
  request<MovesResponse<CompanyMoveRow>>(`/holdings/moves${eventsQuery(f)}`, { signal });

export const getPositionMoves = (f: MovesFilter, signal?: AbortSignal) =>
  request<MovesResponse<PositionMoveRow>>(`/holdings/moves/positions${eventsQuery(f)}`, { signal });

export const getEvents = (f: EventFilter, signal?: AbortSignal) =>
  request<EventsResponse>(`/events${eventsQuery(f)}`, { signal });
export const getCounts = (signal?: AbortSignal) =>
  request<CountsResponse>("/events/counts", { signal });
export const getFlow = (signal?: AbortSignal) => request<FlowResponse>("/flow", { signal });
export const getStatus = (signal?: AbortSignal) => request<StatusResponse>("/status", { signal });
export const getCompanyAsOf = (cik: number, date: string, signal?: AbortSignal) =>
  request<AsOfResponse>(`/company/as-of?cik=${cik}&date=${encodeURIComponent(date)}`, { signal });
export const getFiling = (accession: string, signal?: AbortSignal) =>
  request<FilingResponse>(`/filing?accession=${encodeURIComponent(accession)}`, { signal });
export const getSources = (signal?: AbortSignal) => request<SourcesResponse>("/sources", { signal });
export const getCompany = (cik: number, signal?: AbortSignal) =>
  request<CompanyResponse>(`/company?cik=${encodeURIComponent(String(cik))}`, { signal });
export const findCompanies = (q: string, signal?: AbortSignal) =>
  request<CompaniesResponse>(`/companies?q=${encodeURIComponent(q)}`, { signal });
export const getTrades = (of: { cik: number } | { owner: number }, signal?: AbortSignal) =>
  request<{ marks: Mark[] }>(
    "cik" in of ? `/trades?cik=${of.cik}` : `/trades?owner=${of.owner}`,
    { signal },
  );
export interface Horizon {
  days: number;
  n: number;
  median_return: number | null;
  median_excess: number | null;
  mean_excess: number | null;
  share_up: number | null;
  share_beat: number | null;
}

export interface HistoryResponse {
  prices: {
    imported_at: string | null;
    source: string | null;
    symbols: number;
    first_day: string | null;
    last_day: string | null;
    series_ok: number;
    series_mismatch: number;
    series_unchecked: number;
    outcomes: number;
    benchmark: boolean;
  };
  groups: { kind: string; family: string; count: number; horizons: Horizon[] }[];
}

export interface InsiderRecord {
  owner_cik: number;
  name: string;
  buys: number;
  measured: number;
  companies: number;
  months?: number;
  median_return_12m: number | null;
  median_excess_12m: number | null;
  shrunk_excess_12m?: number | null;
  ci_low_12m?: number | null;
  ci_high_12m?: number | null;
  share_beat_12m: number | null;
  last_buy: string | null;
}

/** `r` and `x`: returns and returns minus the market at 21, 63, 126, 252 trading days. */
export interface Outcome {
  kind: "event" | "buy" | "sale";
  ref: string;
  family: string;
  issuer_cik: number;
  issuer_name: string;
  ticker: string | null;
  owner_cik: number | null;
  traded_on: string | null;
  known_on: string;
  value: number | null;
  entry_day: string;
  r: (number | null)[];
  x: (number | null)[];
}

export const getHistory = (signal?: AbortSignal) => request<HistoryResponse>("/history", { signal });
export const getInsiderRecords = (best: boolean, signal?: AbortSignal) =>
  request<{ caveat?: string; insiders: InsiderRecord[] }>(`/history/insiders?best=${best ? 1 : 0}&min=10&limit=20`, { signal });
export const getExtremes = (family: string, best: boolean, signal?: AbortSignal) =>
  request<{ outcomes: Outcome[] }>(
    `/history/extremes?family=${encodeURIComponent(family)}&best=${best ? 1 : 0}&limit=10`,
    { signal },
  );
export const getOutcomes = (of: { owner: number } | { cik: number }, signal?: AbortSignal) =>
  request<{ outcomes: Outcome[] }>(
    "owner" in of ? `/history/outcomes?owner=${of.owner}` : `/history/outcomes?cik=${of.cik}`,
    { signal },
  );
/** Daily closes (Stooq, split-adjusted) when the company's series passed its check. */
export const getPrices = (cik: number, signal?: AbortSignal) =>
  request<{ symbol: string | null; days: [string, number][] }>(`/prices?cik=${cik}`, { signal });
export interface OfficialTrade {
  bioguide: string | null;
  member: string;
  doc_id: string;
  line_no: number;
  filed_on: string | null;
  report_url: string;
  /** SP spouse, JT joint, DC dependent child; null the member. */
  owner: string | null;
  asset: string;
  ticker: string | null;
  asset_type: string | null;
  /** P, S, S (partial), E */
  tx_type: string;
  tx_date: string | null;
  amount: string;
  amount_min: number | null;
  amount_max: number | null;
  description: string | null;
  issuer_cik: number | null;
}

export interface OfficialTradesResponse {
  total: number;
  limit: number;
  offset: number;
  trades: OfficialTrade[];
  use_limits: string;
}

export interface MemberActivity {
  bioguide: string;
  name: string;
  trades: number;
  buys: number;
  sales: number;
  low_total: number;
  high_total: number;
  first_trade: string | null;
  last_trade: string | null;
  top_tickers: string[];
}

export interface OfficialFilter {
  bioguide?: string;
  ticker?: string;
  cik?: string;
  side?: string;
  since?: string;
  /** self, spouse, joint or child. */
  owner?: string;
  /** A committee id: members seated on it at the snapshot date. */
  committee?: string;
  limit?: number;
  offset?: number;
}

export const getOfficialTrades = (f: OfficialFilter, signal?: AbortSignal) =>
  request<OfficialTradesResponse>(`/officials/trades${eventsQuery(f)}`, { signal });
export const getActiveMembers = (
  f: { since?: string | null; owner?: string; committee?: string },
  signal?: AbortSignal,
) =>
  request<{ members: MemberActivity[] }>(
    `/officials/active${eventsQuery({ limit: 25, since: f.since ?? undefined, owner: f.owner, committee: f.committee })}`,
    { signal },
  );

/** One side of a company or sector in the rankings: the amounts are ranges added up. */
export interface RankSideFigures {
  trades: number;
  members: number;
  low: number;
  high: number;
  /** A top band has no upper end (or an amount is missing): `high` is "at least". */
  open: boolean;
}

export interface RankMember {
  bioguide: string;
  name: string;
  trades: number;
}

export interface RankedCompany {
  issuer_cik: number | null;
  ticker: string | null;
  /** Every ticker reported for it, most trades first. */
  tickers: string[];
  name: string;
  sector: string;
  sector_name: string;
  sic_description: string | null;
  buys: number;
  buyers: number;
  buy_low: number;
  buy_high: number;
  buy_open: boolean;
  sales: number;
  sellers: number;
  sale_low: number;
  sale_high: number;
  sale_open: boolean;
  latest: string | null;
  top_buyers: RankMember[];
  top_sellers: RankMember[];
}

export interface RankedSector {
  sector: string;
  name: string;
  companies: number;
  buys: number;
  buyers: number;
  buy_low: number;
  buy_high: number;
  buy_open: boolean;
  sales: number;
  sellers: number;
  sale_low: number;
  sale_high: number;
  sale_open: boolean;
}

export interface RankingResponse {
  side: string;
  order: string;
  since: string | null;
  until: string | null;
  owner: string | null;
  committee: string | null;
  sector: string | null;
  limit: number;
  counted: number;
  repeats_merged: number;
  left_out: { no_company: number; after_report: number; exchanges: number; not_linked: number };
  total_buys: number;
  total_sales: number;
  companies_total: number;
  companies: RankedCompany[];
  sectors: RankedSector[];
  committee_as_of: string | null;
  committee_note: string;
  note: string;
  use_limits: string;
}

export interface RankingFilterQuery {
  side?: string;
  order?: string;
  since?: string;
  until?: string;
  owner?: string;
  committee?: string;
  sector?: string;
  limit?: number;
}

export const getOfficialRankings = (f: RankingFilterQuery, signal?: AbortSignal) =>
  request<RankingResponse>(`/officials/rankings${eventsQuery(f)}`, { signal });

export interface CommitteeChoice {
  id: string;
  name: string;
  chamber: string;
  members: number;
  traded: number;
}

export interface CommitteeChoicesResponse {
  as_of: string | null;
  committees: CommitteeChoice[];
  note: string;
  use_limits: string;
}

export interface CommitteeSeat {
  id: string;
  name: string;
  chamber: string;
  title: string | null;
  rank: number | null;
  side: string | null;
}

export interface MemberCommitteesResponse {
  bioguide: string;
  as_of: string | null;
  committees: (CommitteeSeat & { subcommittees: CommitteeSeat[] })[];
  note: string;
  use_limits: string;
}

export const getCommitteeChoices = (signal?: AbortSignal) =>
  request<CommitteeChoicesResponse>("/officials/committees", { signal });
export const getMemberCommittees = (bioguide: string, signal?: AbortSignal) =>
  request<MemberCommitteesResponse>(`/officials/committees${eventsQuery({ bioguide })}`, { signal });
export const lookup = (name: string, signal?: AbortSignal) =>
  request<LookupResponse>("/lookup", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ name }),
    signal,
  });

// ---- new filings of the watchlist's pins (POST /v1/watchlist/new) ------------

export interface WatchPin {
  key: string;
  kind: "company" | "investor";
  cik?: number;
  id?: string;
  since?: string;
  seen?: string[];
}

export interface WatchTrade {
  code: string;
  derivative: boolean;
  acquired_disposed: string | null;
  rows: number;
  shares: number | null;
  price_min: number | null;
  price_max: number | null;
  price_missing: boolean;
  first_trade: string;
  last_trade: string;
}

export interface WatchFiling {
  id: string;
  kind: "ownership" | "form144" | "schedule13" | "contest" | "house";
  form: string;
  amendment: boolean;
  public_on: string;
  filing_date_only: boolean;
  url: string;
  issuer_cik: number | null;
  issuer_name: string | null;
  ticker: string | null;
  who: string[];
  trades: WatchTrade[];
  notices: { class_title: string; units: number | null }[];
  percent: number | null;
  shares: number | null;
  house: { tx_type: string; asset: string; amount: string; tx_date: string | null; owner: string | null }[];
  read: boolean;
}

export type WatchSource = "ownership" | "form144" | "schedule13" | "schedule13d" | "contest" | "house";

export interface WatchItemNews {
  key: string;
  checked: WatchSource[];
  problem: "no_number" | "unknown_id" | "no_house_reports" | null;
  files_13f: boolean;
  any_loaded: boolean;
  first_look: boolean;
  total: number;
  rows: WatchFiling[];
  recent: string[];
  markable: boolean;
}

export type WatchNewest = Record<"ownership" | "form144" | "schedule13" | "contest" | "house", string | null>;

export interface WatchNewsResponse {
  read_at: string;
  newest: WatchNewest;
  items: WatchItemNews[];
}

export const getWatchNews = (items: WatchPin[], signal?: AbortSignal) =>
  request<WatchNewsResponse>("/watchlist/new", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ items }),
    signal,
  });

// ---- Form 13F holdings (ADR 0012) --------------------------------------------

export interface FundPosition {
  issuer_cik: number | null;
  issuer_name: string;
  class_title: string;
  put_call: string | null;
  share_type: string;
  shares: number;
  value_usd: number;
  /** In the fund's previous quarter; null = not held then. */
  prev_shares: number | null;
  prev_value_usd: number | null;
  /** Shares held as a percent of the company's shares outstanding, when known. */
  pct_of_company: number | null;
  /** The share count as filed cannot be right; left out of company totals. */
  shares_suspect: boolean;
}

export interface FundHoldingsResponse {
  fund: {
    cik: number;
    name: string;
    period: string;
    prev_period: string | null;
    filed_on: string;
    receipt: string;
    positions: number;
    value_usd: number;
    periods: { period: string; positions: number; value_usd: number }[];
    rows: FundPosition[];
  } | null;
}

export interface CompanyHoldersResponse {
  holders: {
    cik: number;
    period: string;
    prev_period: string | null;
    count: number;
    shares: number;
    value_usd: number;
    new_holders: number;
    sold_out: number;
    /** Positions left out because their share count as filed cannot be right. */
    left_out: number;
    /** The company's shares outstanding at `period`, when known. */
    outstanding: { shares: number; as_of: string; concept: string; receipt: string } | null;
    history: { period: string; holders: number; shares: number; value_usd: number; outstanding: number | null }[];
    rows: {
      cik: number;
      name: string;
      shares: number;
      value_usd: number;
      prev_shares: number | null;
      filed_on: string;
      /** The report names whose accounts each line is for: see `getFamily`. */
      has_members?: boolean;
      receipt: string;
    }[];
  } | null;
}

/** One list of included managers' share of a combination report. */
export interface FamilyPart {
  /** As filed: "21", or "2,3" when several share the account. */
  managers: string;
  who: { number: number; cik: number | null; name: string }[];
  value_usd: number;
}

export interface FamilyResponse {
  family: {
    cik: number;
    period: string;
    total_value_usd: number;
    own_value_usd: number;
    /** Managers the filing lists as included. */
    listed: number;
    receipt: string;
    parts: FamilyPart[];
  } | null;
}

/** A mutual fund or ETF (fund series) holding a company's stock, from Form N-PORT. */
export interface FundRow {
  /** Series id (S000004310) or the key the API gave. */
  id: string;
  name: string;
  registrant_cik: number;
  registrant: string;
  report_date: string;
  filed_on: string;
  shares: number;
  value_usd: number;
  /** Percent of the fund's net assets, as filed. */
  pct_of_fund: number | null;
  net_assets: number | null;
  receipt: string;
}

export interface CompanyFundsResponse {
  funds: {
    cik: number;
    latest_report: string;
    /** Reports older than this are not counted (the fund stopped reporting). */
    counted_from: string;
    count: number;
    shares: number;
    value_usd: number;
    short_funds: number;
    short_shares: number;
    outstanding: { shares: number; as_of: string } | null;
    rows: FundRow[];
  } | null;
}

export interface FundSeriesResponse {
  fund: {
    id: string;
    series_id: string | null;
    name: string;
    registrant_cik: number;
    registrant: string;
    report_date: string;
    filed_on: string;
    net_assets: number | null;
    holdings: number;
    stock_value_usd: number;
    receipt: string;
    reports: { report_date: string; net_assets: number | null; holdings: number }[];
    rows: {
      issuer_cik: number | null;
      issuer_name: string;
      title: string;
      short: boolean;
      shares: number;
      value_usd: number;
      pct_of_fund: number | null;
      country: string | null;
    }[];
  } | null;
}

export const getCompanyFunds = (cik: number, signal?: AbortSignal) =>
  request<CompanyFundsResponse>(`/funds/company?cik=${cik}&limit=25`, { signal });
export const getFundSeries = (id: string, signal?: AbortSignal) =>
  request<FundSeriesResponse>(`/funds/series?id=${encodeURIComponent(id)}&limit=100`, { signal });
export const findFunds = (q: string, signal?: AbortSignal) =>
  request<{ funds: { id: string; name: string; registrant: string; report_date: string }[] }>(
    `/funds/search?q=${encodeURIComponent(q)}`,
    { signal },
  );

export interface HolderSource {
  /** 13f, 13d, 13g or form4 */
  kind: string;
  as_of: string;
  filed_on: string;
  shares: number | null;
  percent: number | null;
  detail: string;
  receipt: string;
  /** Share class title for detailed Form 3/4/5 rows. */
  security_title?: string | null;
  /** Filing date of a later filing by the same owner reporting the same class without this line. */
  not_repeated_in?: string | null;
  /** True when the balance comes from a holding-only row (no trade). */
  from_holding?: boolean;
}

export interface HolderLine {
  name: string;
  ciks: number[];
  /** cik, cik+name, name or alone */
  linked_by: string;
  roles: string | null;
  shares: number;
  /** Newest first. */
  sources: HolderSource[];
}

export interface HolderViewResponse {
  holders: {
    cik: number;
    period: string | null;
    outstanding: { shares: number; as_of: string } | null;
    total_lines: number;
    managers_13f: number;
    stakes_listed: number;
    stakes_exited: number;
    insiders_listed: number;
    /** Form 3/4/5 filings in the last 3 years whose full details are not loaded yet. */
    insider_details_missing?: number;
    insider_filings?: number;
    insider_latest_filed_on?: string | null;
    /** Form 3/4/5 amendments in the last 3 years excluded from holdings. */
    insider_amendments_held_back?: number;
    insider_amendments_ambiguous?: number;
    insider_amendments_unlinked?: number;
    rows: HolderLine[];
  } | null;
}

export interface ProfileChange {
  prev_period: string;
  new_positions: number;
  closed_positions: number;
  added_to: number;
  trimmed: number;
  bought_usd: number;
  sold_usd: number;
  turnover_pct: number;
}

export interface ManagerProfileResponse {
  profile: {
    cik: number;
    period: string;
    loaded_quarters: number;
    sic_coverage_pct: number;
    quarters: {
      period: string;
      positions: number;
      value_usd: number;
      top1_pct: number;
      top10_pct: number;
      half_value_positions: number;
      change: ProfileChange | null;
    }[];
    long_held: { issuer_cik: number | null; issuer_name: string; quarters: number; value_usd: number }[];
    sectors: { division: string; name: string; value_usd: number; pct: number; prev_pct: number | null }[];
    industries: { description: string; value_usd: number; pct: number }[];
  } | null;
}

export const getManagerProfile = (cik: number, signal?: AbortSignal) =>
  request<ManagerProfileResponse>(`/holdings/profile?cik=${cik}`, { signal });
export interface QuarterMover {
  cik: number;
  name: string;
  before: number;
  after: number;
  /** Managers added together under this name (1 unless families are grouped). */
  family_size: number;
}

export interface QuarterChange {
  period: string;
  holders: number;
  shares: number;
  outstanding: number | null;
  prev_period: string | null;
  new_holders: number;
  closed_holders: number;
  increased: number;
  decreased: number;
  bought_shares: number;
  sold_shares: number;
  top_buyers: QuarterMover[];
  top_sellers: QuarterMover[];
}

export interface OwnershipChangesResponse {
  changes: { cik: number; quarters: QuarterChange[] } | null;
}

export const getOwnershipChanges = (cik: number, families: boolean, signal?: AbortSignal) =>
  request<OwnershipChangesResponse>(`/holdings/changes?cik=${cik}${families ? "&families=1" : ""}`, { signal });
export const getHolderView = (cik: number, signal?: AbortSignal, limit = 30) =>
  request<HolderViewResponse>(`/holders?cik=${cik}&limit=${limit}`, { signal });
export const getFundHoldings = (cik: number, signal?: AbortSignal) =>
  request<FundHoldingsResponse>(`/holdings/fund?cik=${cik}&limit=200`, { signal });
export const getFamily = (cik: number, issuer?: number, signal?: AbortSignal) =>
  request<FamilyResponse>(`/holdings/family?cik=${cik}${issuer ? `&issuer=${issuer}` : ""}`, { signal });
export const getCompanyHolders = (cik: number, signal?: AbortSignal) =>
  request<CompanyHoldersResponse>(`/holdings/company?cik=${cik}&limit=25`, { signal });

export interface Form144Class {
  class_title: string;
  units: number | null;
  market_value: number | null;
}

export interface Form144Notice {
  accession: string;
  url: string;
  company_cik: number;
  company: string;
  ticker: string | null;
  notice_date: string | null;
  filed_on: string | null;
  class_title: string | null;
  units: number | null;
  market_value: number | null;
  /** Every class the notice names, in order; the three fields above are the first. */
  classes: Form144Class[];
  plan_adoption_dates: string[];
  relationships: string[];
}

export interface PlanDisclosure {
  accession: string;
  url: string;
  company_cik: number;
  company: string;
  ticker: string | null;
  report_type: string | null;
  period_end: string | null;
  filed_on: string | null;
  title: string | null;
  adopted: boolean;
  terminated: boolean;
  rule_10b5_1: boolean;
  adoption_date: string | null;
  termination_date: string | null;
  securities_amount: number | null;
  duration_days: number | null;
}

export interface InvestorNoticesResponse {
  form144_total: number;
  form144: Form144Notice[];
  plans_total: number;
  plans: PlanDisclosure[];
}

export interface InvestorLink {
  identity: string;
  rule: string;
  tier: string;
  evidence_url: string | null;
  evidence_accession: string | null;
  known_on: string | null;
  note: string;
}

export interface InvestorRelation {
  id: string;
  name: string;
  kind: string;
  rule: string;
  evidence_accession: string;
  evidence_url: string | null;
  filings: number;
  first_on: string | null;
  last_on: string | null;
  other_is_parent: boolean | null;
}

export interface InvestorAlias {
  name: string;
  source: string;
  from: string | null;
  to: string | null;
}

export interface InvestorView {
  id: string;
  redirected_from: string | null;
  kind: string;
  kind_by: string;
  name: string;
  first_on: string | null;
  last_on: string | null;
  filings: number;
  identities: { key: string; kinds: string }[];
  links: InvestorLink[];
  aliases: InvestorAlias[];
  relationships: InvestorRelation[];
}

/** One investor's links, aliases and relationships from the registry. */
export const getInvestor = (id: string, signal?: AbortSignal) =>
  request<{ investor: InvestorView | null }>(`/investor?id=${encodeURIComponent(id)}`, { signal });

/** Full profile card directly by investor id (`inv:...`, including redirects) or identity key. */
export const getInvestorCard = (id: string, signal?: AbortSignal) =>
  request<{ card: Candidate | null }>(`/investor/card?id=${encodeURIComponent(id)}`, { signal });

/** Form 144 notices and trading plans of the investor behind an identity key (`cik:123` or `inv:...`). */
export const getInvestorNotices = (key: string, signal?: AbortSignal) =>
  request<InvestorNoticesResponse>(`/investor/notices?id=${encodeURIComponent(key)}`, { signal });

export interface ReviewCandidate {
  investor_id: string;
  /** The identity key to write in a correction line (`cik:1234`). */
  anchor: string;
  name: string;
  kind: string;
  filings: number;
  first_on: string | null;
  last_on: string | null;
  /** Form 3/4/5 roles and companies, when known. */
  detail: string | null;
}

export interface ReviewDecision {
  action: "link" | "split";
  identity_a: string;
  name_a: string;
  identity_b: string;
  name_b: string;
  proof: string;
  proof_url: string | null;
  reviewer: string;
  decided_on: string;
  note: string;
  applied: boolean;
  outcome: string;
}

export interface ReviewItem {
  id: number;
  rule: string;
  /** The identity the question is about (`holder:ACME FUND`, `f144:<company>:<name>`, `bioguide:P000197`). */
  identity: string;
  subject: string;
  context: string;
  note: string;
  /** The filing that shows the name, to start a proof from. */
  accession: string | null;
  url: string | null;
  candidates: ReviewCandidate[];
}

export interface ReviewResponse {
  total: number;
  rules: { rule: string; open: number }[];
  built_at: string | null;
  corrections_applied: number;
  items: ReviewItem[];
  history_total: number;
  history: ReviewDecision[];
}

/** Open questions of the investor registry. Read only: decisions are lines in `registry/corrections.tsv`. */
export const getReview = (rule: string, limit: number, offset: number, signal?: AbortSignal) => {
  const q = new URLSearchParams({ limit: String(limit), offset: String(offset) });
  if (rule) q.set("rule", rule);
  return request<ReviewResponse>(`/review?${q.toString()}`, { signal });
};

// ---- evidence studies (roadmap Phase 4) -----------------------------------

/** `[lo, hi, adjusted lo, adjusted hi]`: the 95% range and the range adjusted for the study's comparisons. */
export type StudyRange = [number, number, number, number];

export interface StudyFigure {
  /** Method 4 only: the delisting scenario (`-100%`, `-30%`, `0%`) of a sensitivity figure; absent for base figures. */
  scenario?: string | null;
  kind: "group" | "contrast";
  grp: string;
  horizon: 252 | 63;
  population: number;
  no_series: number;
  not_in_file?: number;
  series_mismatch?: number;
  series_unchecked?: number;
  no_ticker?: number;
  no_entry: number;
  too_recent: number;
  ended: number;
  delisted?: number;
  measured: number;
  no_cell: number;
  median_m: number | null;
  m: StudyRange | null;
  share_beat: number | null;
  share: StudyRange | null;
  median_x: number | null;
  median_r: number | null;
  median_sector_m: number | null;
  sector_n: number;
  ended_median_r63: number | null;
  ended_r63_n: number;
  /** Method 2/3 only: distinct clusters and the largest one's share of the cases. */
  clusters: number | null;
  top_cluster_share: number | null;
  finding: boolean;
  concentrated: boolean;
}

export interface StudyRunView {
  run_id: number;
  /** False when the spec text changed after this run (run it again). */
  spec_matches: boolean;
  spec_sha256: string;
  ledger_date: string | null;
  price_end: string;
  run_at: string;
  draws: number;
  seed: number;
  seconds: number;
  survivors_only?: boolean;
  figures: StudyFigure[];
  /** Method 4: the 12-month figures again with delisted cases given an assumed return, one set per scenario. */
  sensitivity?: StudyFigure[];
}

export interface SpecSection {
  title: string;
  text: string;
}

export interface StudyView {
  id: string;
  name: string;
  version: number;
  method: string;
  cluster: string | null;
  comparisons: number;
  groups: string[];
  contrasts: [string, string][];
  sections: SpecSection[];
  run: StudyRunView | null;
}

export interface StudiesResponse {
  studies: StudyView[];
  methods: { id: string; sections: SpecSection[] }[];
}

export interface StudyCase {
  group: string;
  kind: string;
  ref: string;
  issuer_cik: number | null;
  issuer_name: string | null;
  known_on: string;
  entry_day: string | null;
  status: "no_series" | "no_entry" | "too_recent" | "ended" | "measured";
  size_band: string | null;
  receipt: string | null;
  url: string | null;
  cluster: string | null;
}

export const getStudies = (signal?: AbortSignal) => request<StudiesResponse>("/studies", { signal });
export const getStudyCases = (
  id: string,
  opts: { group?: string; status?: string; offset?: number; limit?: number },
  signal?: AbortSignal,
) => {
  const q = new URLSearchParams({ id });
  if (opts.group) q.set("group", opts.group);
  if (opts.status) q.set("status", opts.status);
  q.set("limit", String(opts.limit ?? 50));
  q.set("offset", String(opts.offset ?? 0));
  return request<{ total: number; limit: number; offset: number; cases: StudyCase[] }>(`/studies/cases?${q}`, {
    signal,
  });
};

/** Downloads a study's figures or cases as CSV (no prices) through the same sign-in as every request. */
export async function downloadStudyCsv(id: string, what: "figures" | "cases"): Promise<void> {
  const path = `/v1/studies/${what}.csv?id=${encodeURIComponent(id)}`;
  let url = path;
  let headers: Record<string, string> = {};
  if (!SERVED) {
    const { baseUrl, token } = loadSettings();
    if (!token) throw new ApiError(0, "No token yet: open Settings and paste the one `oe serve` prints.");
    url = baseUrl.replace(/\/+$/, "") + path;
    headers = { Authorization: `Bearer ${token}` };
  }
  const res = await fetch(url, { headers, credentials: "same-origin" });
  if (!res.ok) throw new ApiError(res.status, "This study has not been run yet (oe study <name>).");
  const blob = await res.blob();
  const urlObj = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = urlObj;
  a.download = `${id.replace("@", ".v")}-${what}.csv`;
  a.click();
  setTimeout(() => URL.revokeObjectURL(urlObj), 1000);
}

// ---- pre-registered research models (ADR 0016) ----------------------------

export interface ModelSkillSummary {
  n: number;
  positives: number;
  months: number;
  companies: number;
  ll_baseline: number;
  ll_model: number;
  delta_ll: number;
  ll_skill: number;
  skill_ci_low: number | null;
  skill_ci_high: number | null;
  delta_ci_low: number | null;
  delta_ci_high: number | null;
  brier_baseline: number;
  brier_model: number;
  brier_skill: number;
  roc_auc: number | null;
  ece: number;
}

export interface ModelFold {
  year: number;
  train_n: number;
  test_n: number;
  positives: number;
  ll_baseline: number;
  ll_model: number;
  ll_skill: number;
  brier_skill: number;
  roc_auc: number | null;
  ece: number;
}

export interface ModelReliabilityBin {
  bin: number;
  count: number;
  mean_pred: number;
  mean_obs: number;
  min_pred: number;
  max_pred: number;
}

export interface ModelIsotonicBlock {
  mean_logit: number;
  cases: number;
  positives: number;
  prob: number;
}

export interface ModelWeights {
  intercept: number;
  lambda: number;
  /** Absent on runs stored before `model_method@2` (they are Platt). */
  calibration?: "platt" | "isotonic";
  platt_a?: number;
  platt_b?: number;
  isotonic?: ModelIsotonicBlock[];
  isotonic_raised?: number;
  features: { name: string; weight: number; mean: number; std: number }[];
}

export interface ModelRunView {
  run_id: number;
  model_id: string;
  track: number;
  method: string;
  spec_sha256: string;
  ledger_date: string | null;
  price_end: string | null;
  train_start: string | null;
  train_end: string | null;
  lockbox_start: string;
  lockbox_end: string;
  lockbox_opened: boolean;
  survivors_only: boolean;
  no_live_edge: boolean;
  verdict: "pass" | "not_shown" | "kill";
  metrics: {
    positive_folds: number;
    total_folds: number;
    /** Form 15/25 filings inside the label window (`horizon_days`, despite the name). */
    deregistered_30d: number;
    /** Named diagnostic counts (exclusions, cases per year); absent on older runs. */
    counts?: Record<string, number>;
    folds: ModelFold[];
    pooled_walkforward: ModelSkillSummary;
    lockbox: ModelSkillSummary | null;
    /** Asked for but kept closed: the spec's opening condition was not met. */
    lockbox_withheld?: string | null;
  };
  reliability: ModelReliabilityBin[];
  weights: ModelWeights;
  ran_at: string;
}

export interface ModelSpecView {
  model_id: string;
  name: string;
  version: number;
  track: number;
  method: string;
  spec_sha256: string;
  lockbox_start: string;
  lockbox_end: string;
  /** Label window in calendar days. */
  horizon_days: number;
  survivors_only: boolean;
  spec: string;
  latest_run: ModelRunView | null;
}

export interface ModelsResponse {
  method: string;
  caveat: string;
  models: ModelSpecView[];
}

export interface ModelScoreView {
  run_id: number;
  model_id: string;
  case_ref: string;
  issuer_cik: number;
  known_on: string;
  split: string;
  prob: number;
  ci_low: number;
  ci_high: number;
  base_rate: number;
  similar_n: number;
  receipts: { feature: string; log_odds: number }[];
}

export interface ModelScoresResponse {
  caveat: string;
  scores: ModelScoreView[];
}

export const getModels = (signal?: AbortSignal) => request<ModelsResponse>("/models", { signal });
export const getModelScores = (cik: number, signal?: AbortSignal) =>
  request<ModelScoresResponse>(`/models/score?cik=${encodeURIComponent(String(cik))}`, { signal });

// ---- Research (Round 2 walk-forward summary + forward readiness) ----------

export interface ResearchInterval {
  skill: number | null;
  low: number | null;
  high: number | null;
}

export interface ResearchYear {
  year: number;
  cases: number;
  positives: number;
  skill_vs_base: number | null;
  skill_vs_r1: number | null;
}

export interface ResearchBin {
  bin: number;
  cases: number;
  predicted: number;
  observed: number;
}

export interface ResearchRow {
  arm: string;
  arm_label: string;
  learner: string;
  learner_label: string;
  hypothesis: "reference" | "H1" | "H2";
  features: number | null;
  vs_base: ResearchInterval | null;
  vs_r1: ResearchInterval | null;
  roc_auc: number | null;
  ece: number | null;
  ece_low: number | null;
  ece_high: number | null;
  cox_intercept: number | null;
  cox_slope: number | null;
  positive_years_vs_base: number | null;
  positive_years_vs_r1: number | null;
  years_required: number | null;
  graduates: boolean;
  per_year?: ResearchYear[];
  reliability?: ResearchBin[];
}

export interface ResearchTarget {
  target: string;
  question: string;
  short: string;
  model_id: string | null;
  export_rows: number | null;
  export_positives: number | null;
  scored_rows: number | null;
  scored_positives: number | null;
  issuers: number | null;
  first_year: number | null;
  last_year: number | null;
  decision: string | null;
  candidate_arm: string | null;
  drivers_arm: string;
  drivers: { feature: string; share: number | null }[];
  rows: ResearchRow[];
}

export interface ResearchSummary {
  schema: "oe.research_ui.v1";
  study: string | null;
  spec_sha256: string | null;
  k_comparisons: number | null;
  draws: number | null;
  started: string | null;
  finished: string | null;
  hardware: string | null;
  gates: { min_lift: number; max_ece: number; max_cox_abs_intercept: number };
  targets: ResearchTarget[];
}

export interface ForwardStatus {
  schema: "oe.forward_status.v1";
  model_id: string;
  method: string;
  spec_sha256: string;
  artifact_sha256: string;
  trained_through: string;
  train_rows: number;
  train_positives: number;
  horizon_days: number;
  lockbox_start: string;
  lockbox_end: string;
  ready_after: string;
  ledger_date: string;
  opened: boolean;
  cases: number;
  issuers: number;
  resolved: number;
  pending: number;
  by_month: { month: string; cases: number; resolved: number }[];
}

export interface ResearchResponse {
  caveat: string;
  study: ResearchSummary | null;
  forward: ForwardStatus[];
}

export const getResearch = (signal?: AbortSignal) => request<ResearchResponse>("/research", { signal });

// ---- personal Strategy Lab (ADR 0018), local use only -----------------------

export interface LabStrategyLine {
  hash: string;
  name: string;
  family: string;
  tier: "T0" | "T1" | "T2" | "T3" | "retired";
  dev_runs: number;
  holdout_looked: boolean;
  frozen: boolean;
  created_at: string;
  development: LabRunSummary | null;
}

export interface LabRunSummary {
  window_start: string | null;
  window_end: string | null;
  ann_return: number | null;
  spy_ann_return: number | null;
  trades: number | null;
  excess_placebo: LabInterval;
}

export interface LabOverview {
  caveat: string;
  price_end: string | null;
  trials: number;
  holdout_looks: number;
  worn_after_looks: number;
  strategies: LabStrategyLine[];
}

export interface LabInterval {
  mean: number | null;
  lo: number | null;
  hi: number | null;
}

export interface LabScenario {
  scenario: number | null;
  ann_return: number | null;
  total_return: number | null;
  sharpe: number | null;
  max_drawdown: number | null;
  hit_rate: number | null;
  trades: number;
  avg_positions: number | null;
  excess_vs_spy_ann: number | null;
}

export interface LabResult {
  window: { start: string; end: string };
  headline_scenario: number | null;
  scenarios: LabScenario[];
  headline: LabScenario;
  spy: { ann_return: number | null; total_return: number | null };
  placebo: { draws: number; median_ann: number | null; p05_ann: number | null; p95_ann: number | null };
  excess_spy: LabInterval;
  excess_placebo: LabInterval;
  deflated_sharpe: number | null;
  fragile_to_delistings: boolean;
  unpriceable_share: number | null;
  per_year: { year: number; strategy: number | null; spy: number | null; placebo: number | null }[];
  curves?: LabCurves;
}

/** Growth of $1, one point per trading day. */
export interface LabCurves {
  dates: string[];
  strategy: (number | null)[];
  spy: (number | null)[];
  placebo_p05: (number | null)[];
  placebo_median: (number | null)[];
  placebo_p95: (number | null)[];
}

export interface LabRun {
  run_id: number;
  run_at: string;
  price_end: string;
  window_start: string;
  window_end: string;
  is_holdout: boolean;
  trial_number: number | null;
  result: LabResult;
}

export interface LabStrategyDetail {
  caveat: string;
  hash: string;
  name: string;
  tier: LabStrategyLine["tier"];
  frozen: boolean;
  definition: unknown;
  development: LabRun | null;
  holdout: LabRun | null;
  paper_rows: number;
  chain_problems: string[];
}

export interface LabPick {
  strategy: string;
  hash: string;
  tier: string;
  family: string;
  known_on: string;
  receipt: string;
  rank_value: number | null;
  last_close: number | null;
  change_since_entry: number | null;
  excess_lo: number | null;
  excess_mean: number | null;
  excess_hi?: number | null;
  deflated_sharpe: number | null;
  from_holdout: boolean;
  forward: string | null;
  frozen: boolean;
}

export interface LabRecommendation {
  issuer_cik: number;
  name: string | null;
  ticker: string | null;
  best_tier: string;
  serious: boolean;
  picks: LabPick[];
  evidence: string[];
  against: { severity: "serious" | "warn" | "info"; text: string }[];
}

export interface LabRecommendations {
  as_of: string;
  price_end: string;
  price_age_days: number;
  stale: boolean;
  heading: string;
  sentence: string;
  frozen_strategies: number;
  trials: number;
  holdout_looks: number;
  rows: LabRecommendation[];
  caveats: string[];
}

export const getLab = (signal?: AbortSignal) => request<LabOverview>("/lab", { signal });
export const getLabStrategy = (hash: string, signal?: AbortSignal) =>
  request<LabStrategyDetail>(`/lab/strategy?hash=${encodeURIComponent(hash)}`, { signal });
export const getLabRecommendations = (scope: "frozen" | "tested", signal?: AbortSignal) =>
  request<LabRecommendations>(`/lab/recommendations?scope=${scope}`, { signal });

/** `GET /v1/company/context`: what surrounds a company, from filings already loaded. */
export interface FinItem {
  concept: string;
  /** `year`, `quarter` or `balance`. */
  kind: string;
  period_start: string | null;
  period_end: string;
  filed: string;
  value: number;
  receipt: Receipt;
}
export interface FinMetric {
  key: string;
  label: string;
  latest: FinItem | null;
  annual: FinItem | null;
}
export interface StatusBadge {
  /** `bankruptcy`, `delisting` or `deregistration`. */
  kind: string;
  label: string;
  known_on: string;
  receipt: Receipt;
}
export interface CompanyContextResponse {
  cik: number;
  industry: { sic: string; description: string; division: string; division_name: string } | null;
  peers: {
    /** `managers`, `shares` or `none`. */
    basis: string;
    period: string | null;
    total: number;
    items: { cik: number; name: string; ticker: string | null; managers: number | null; shares: number | null }[];
  };
  former_names: { name: string; from: string | null; to: string | null }[];
  financials: {
    metrics: FinMetric[];
    annual: {
      period_end: string;
      revenue: number | null;
      revenue_concept: string | null;
      net_income: number | null;
      net_income_concept: string | null;
    }[];
    shares_outstanding: { shares: number; period: string; as_of: string; concept: string; receipt: Receipt } | null;
  };
  status: { kind: string; label: string; known_on: string; form: string; item: string; receipt: Receipt }[];
  badge: StatusBadge | null;
  eight_k: {
    total: number;
    filings: { form: string; known_on: string; items: { item: string; name: string }[]; receipt: Receipt }[];
  };
  contests: { total: number; filings: { form: string; known_on: string; filers: string[]; receipt: Receipt }[] };
  form144: {
    total: number;
    notices: {
      notice_date: string | null;
      filed_on: string;
      seller: string;
      investor_id: string | null;
      relationships: string[];
      classes: { class_title: string; units: number | null; market_value: number | null }[];
      receipt: Receipt;
    }[];
  };
  plans: {
    total: number;
    rows: {
      filed_on: string;
      report_type: string | null;
      period_end: string | null;
      person: string | null;
      title: string | null;
      investor_id: string | null;
      adopted: boolean;
      terminated: boolean;
      rule_10b5_1: boolean;
      adoption_date: string | null;
      termination_date: string | null;
      receipt: Receipt;
    }[];
  };
}
export const getCompanyContext = (cik: number, signal?: AbortSignal) =>
  request<CompanyContextResponse>(`/company/context?cik=${encodeURIComponent(String(cik))}`, { signal });

export interface FormDRelatedPerson {
  name: string;
  relationships: string[];
  clarification: string | null;
  /** The registry's investor, when it tied this exact name to an insider of the same company. */
  investor_id: string | null;
}

export interface PrivateOffering {
  accession: string;
  url: string;
  file_number: string | null;
  filed_on: string;
  first_filed_on: string;
  statements: number;
  submission_type: string;
  issuer_name: string;
  entity_type: string | null;
  industry_group: string | null;
  fund_type: string | null;
  exemptions: string[];
  first_sale_on: string | null;
  total_offering: number | null;
  total_offering_indefinite: boolean;
  amount_sold: number | null;
  remaining: number | null;
  remaining_indefinite: boolean;
  investors: number | null;
  minimum_investment: number | null;
  related: FormDRelatedPerson[];
}

export interface PrivateRaisesResponse {
  cik: number;
  offerings_total: number;
  offerings: PrivateOffering[];
  years: { year: number; offerings: number; amount_sold: number; amount_offered: number }[];
}

/** The company's private offerings from Form D filings, each as last stated. */
export const getPrivateRaises = (cik: number, signal?: AbortSignal) =>
  request<PrivateRaisesResponse>(`/company/private-raises?cik=${encodeURIComponent(String(cik))}`, { signal });

export type WashingtonStatus = "found" | "none_found" | "not_loaded";

export interface LobbyingQuarter {
  year: number;
  quarter: number;
  own: number | null;
  firms: number | null;
  total: number | null;
  basis: "own" | "firms" | "none";
  own_reports: number;
  firm_reports: number;
  reports_without_amount: number;
}

export interface LobbyingReport {
  uuid: string;
  url: string;
  filing_type: string;
  year: number;
  quarter: number;
  posted_on: string;
  registrant: string;
  client: string;
  own: boolean;
  amount: number | null;
  lobbyists: number;
  covered_positions: number;
  issues: string[];
}

export interface Lobbying {
  status: WashingtonStatus;
  periods: { year: number; quarter: number; read_on: string }[];
  accessed_on: string | null;
  quarters: LobbyingQuarter[];
  issues: { code: string; name: string; reports: number }[];
  firms: { name: string; reports: number; income: number | null }[];
  latest: LobbyingReport[];
  client_names: string[];
  reports_total: number;
  notice: string;
}

export interface Contracts {
  status: WashingtonStatus;
  fetched_on: string | null;
  years: { fiscal_year: number; amount: number; unfinished: boolean }[];
  agencies: { name: string; amount: number }[];
  recipients: { name: string; uei: string | null; level: "P" | "R"; url: string }[];
  notice: string;
}

export interface WashingtonResponse {
  cik: number;
  note: string;
  lobbying: Lobbying;
  contracts: Contracts | null;
}

/** The company's lobbying reports and federal contracts, as separate records. */
export const getWashington = (cik: number, signal?: AbortSignal) =>
  request<WashingtonResponse>(`/company/washington?cik=${encodeURIComponent(String(cik))}`, { signal });

export interface FormDRole {
  accession: string;
  url: string;
  issuer_cik: number;
  issuer_name: string;
  file_number: string | null;
  filed_on: string;
  name_as_filed: string;
  relationships: string[];
  clarification: string | null;
  total_offering: number | null;
  total_offering_indefinite: boolean;
  amount_sold: number | null;
  first_sale_on: string | null;
}

export interface InvestorFormDResponse {
  total: number;
  roles: FormDRole[];
}

/** Private offerings that name the investor as officer, director or promoter. */
export const getInvestorFormD = (key: string, signal?: AbortSignal) =>
  request<InvestorFormDResponse>(`/investor/form-d?id=${encodeURIComponent(key)}`, { signal });

// ---- Network & board interlocks (GET /v1/network*) -------------------------

export type NetworkNodeKind = "company" | "person" | "fund" | "official";

export interface NetworkNode {
  /** `inv:...` for investors, `co:<cik>` for companies. */
  id: string;
  kind: NetworkNodeKind;
  label: string;
  ticker: string | null;
  cik: number | null;
  summary: string;
  /** 0 centre, 1 neighbour, 2 neighbour of a neighbour. */
  depth: number;
  /** Neighbours found at this node but not shown; null if not expanded. */
  more: number | null;
}

export interface NetworkEdge {
  from: string;
  to: string;
  kind: string;
  label: string;
  why: string;
  on: string | null;
  since: string | null;
  accession: string | null;
  url: string | null;
  /** 0..1 drawing weight. */
  weight: number;
}

export interface NetworkGraph {
  center: string;
  depth: number;
  all_time: boolean;
  as_of: string;
  period_13f: string | null;
  truncated: number;
  node_limit_hit: boolean;
  nodes: NetworkNode[];
  edges: NetworkEdge[];
}

export interface NetworkResponse {
  network: NetworkGraph | null;
}

export interface SharedRole {
  investor_id: string;
  name: string;
  role_here: string;
  role_there: string;
  here_on: string;
  there_on: string;
  here_accession: string;
  here_url: string;
  there_accession: string;
  there_url: string;
}

export interface InterlockCompany {
  cik: number;
  name: string;
  ticker: string | null;
  people: SharedRole[];
}

export interface InterlocksData {
  cik: number;
  name: string;
  ticker: string | null;
  as_of: string;
  board_people: number;
  companies: InterlockCompany[];
}

export interface InterlocksResponse {
  interlocks: InterlocksData | null;
}

export interface LeaderCompany {
  cik: number;
  name: string;
  ticker: string | null;
  role: string;
  on: string;
}

export interface LeaderPerson {
  investor_id: string;
  name: string;
  companies_total: number;
  companies: LeaderCompany[];
}

export interface LeaderCompanyRow {
  cik: number;
  name: string;
  ticker: string | null;
  connected: number;
  shared_people: number;
}

export interface LeadersData {
  as_of: string;
  multi_board_people: number;
  people: LeaderPerson[];
  companies: LeaderCompanyRow[];
}

export interface LeadersResponse {
  leaders: LeadersData;
}

export const getNetwork = (
  center: { cik: number } | { id: string },
  opts: { depth?: 1 | 2; all_time?: boolean } = {},
  signal?: AbortSignal,
) => {
  const q = eventsQuery({
    cik: "cik" in center ? center.cik : undefined,
    id: "id" in center ? center.id : undefined,
    depth: opts.depth === 2 ? 2 : undefined,
    all_time: opts.all_time ? 1 : undefined,
  });
  return request<NetworkResponse>(`/network${q}`, { signal });
};

export const getInterlocks = (cik: number, signal?: AbortSignal) =>
  request<InterlocksResponse>(`/network/interlocks?cik=${encodeURIComponent(String(cik))}`, { signal });

export const getNetworkLeaders = (limit = 25, signal?: AbortSignal) =>
  request<LeadersResponse>(`/network/leaders?limit=${encodeURIComponent(String(limit))}`, { signal });

// ---- proxy voting records (GET /v1/votes/*, Form N-PX) ---------------------

/** Shares voted on one matter, or a group of matters, by funds or managers. */
export interface VoteTally {
  /** `null` for a group of matters: report counts cannot be added. */
  reports: number | null;
  reports_against: number | null;
  reports_against_mgmt: number | null;
  for: number;
  against: number;
  abstain: number;
  withhold: number;
  other: number;
  with_mgmt: number;
  against_mgmt: number;
}

export type VoteGroupId = "say_on_pay" | "directors" | "shareholder" | "other";

export interface VoteMatter {
  matter_id: number;
  wording: string;
  categories: string[];
  by_holder: boolean | null;
  group: VoteGroupId;
  funds: VoteTally | null;
  managers: VoteTally | null;
}

export interface VoteMeeting {
  date: string;
  fund_reports: number;
  manager_reports: number;
  groups: { group: VoteGroupId; matters: number; funds: VoteTally; managers: VoteTally }[];
  matters: VoteMatter[];
  matters_total: number;
}

export interface CompanyVotesResponse {
  cik: number;
  name: string | null;
  note: string;
  coverage: { season: number; fund_reports: number; manager_reports: number; last_filed: string }[];
  seasons: number[];
  season: number | null;
  meetings: VoteMeeting[];
}

export interface MatterVoter {
  filer_cik: number;
  filer_name: string;
  kind: "fund" | "manager";
  series_id: string | null;
  series_name: string | null;
  for: number;
  against: number;
  abstain: number;
  withhold: number;
  other: number;
  against_mgmt: number;
  with_mgmt: number;
  mgmt_unknown: boolean;
  known_on: string;
  url: string;
}

export interface MatterVotesResponse {
  matter_id: number;
  cik: number;
  name: string | null;
  meeting_date: string;
  wording: string;
  note: string;
  voters_total: number;
  voters: MatterVoter[];
}

export interface FilerVote {
  matter_id: number;
  cik: number;
  name: string | null;
  date: string;
  wording: string;
  for: number;
  against: number;
  abstain: number;
  withhold: number;
  other: number;
  against_mgmt: number;
  with_mgmt: number;
}

export interface FilerVotes {
  filer_cik: number;
  filer_name: string;
  kind: "fund" | "manager";
  series_id: string | null;
  series_name: string | null;
  note: string;
  seasons: number[];
  season: number;
  meetings_total: number;
  matters_total: number;
  against_mgmt_total: number;
  meetings: {
    cik: number;
    name: string | null;
    ticker: string | null;
    date: string;
    matters: number;
    against_mgmt_matters: number;
  }[];
  against_mgmt: FilerVote[];
  company: FilerVote[];
  filings: { url: string; filed_on: string; amendment: boolean; mgmt_unknown: boolean }[];
}

export const getCompanyVotes = (cik: number, of: { season?: number; meeting?: string }, signal?: AbortSignal) =>
  request<CompanyVotesResponse>(
    `/votes/company?cik=${cik}${of.meeting ? `&meeting=${of.meeting}` : of.season ? `&season=${of.season}` : ""}`,
    { signal },
  );
export const getMatterVotes = (id: number, againstOnly: boolean, signal?: AbortSignal) =>
  request<MatterVotesResponse>(`/votes/matter?id=${id}${againstOnly ? "&side=against_management" : ""}`, { signal });
export const getFilerVotes = (
  of: { series: string } | { cik: number },
  q: { season?: number; offset?: number; company?: number },
  signal?: AbortSignal,
) => {
  const p = new URLSearchParams("series" in of ? { series: of.series } : { cik: String(of.cik) });
  if (q.season) p.set("season", String(q.season));
  if (q.offset) p.set("offset", String(q.offset));
  if (q.company) p.set("company", String(q.company));
  return request<{ votes: FilerVotes | null }>(`/votes/fund?${p}`, { signal });
};
