import { hashFor } from "./router";

export interface ScreenerPreset {
  id: string;
  label: string;
  note: string;
  params: Record<string, string | undefined>;
}

/** One-click filing screens inspired by OpenInsider / WhaleWisdom. */
export const SCREENER_PRESETS: ScreenerPreset[] = [
  {
    id: "cluster_500k",
    label: "Cluster buys ≥ $500K",
    note: "3+ insiders buying together on the open market",
    params: { rule: "insider.cluster_buy", min_amount: "500000" },
  },
  {
    id: "planned_5m",
    label: "Planned sales ≥ $5M",
    note: "Large Form 144 notices of upcoming insider sales",
    params: { rule: "insider.planned_sale", min_amount: "5000000" },
  },
  {
    id: "new_13d",
    label: "New activist 13Ds",
    note: "Fresh >5% stakes with activist intent",
    params: { rule: "activist.new_13d" },
  },
  {
    id: "passive_to_active",
    label: "Passive → Active",
    note: "Holders switching from 13G to 13D",
    params: { rule: "activist.passive_to_active" },
  },
  {
    id: "proxy_contest",
    label: "Proxy contests",
    note: "Active board fights and contested solicitations",
    params: { rule: "activist.proxy_contest" },
  },
  {
    id: "f13_new_50m",
    label: "New 13F stakes ≥ $50M",
    note: "Institutional funds opening large positions",
    params: { rule: "fund.new_position", min_amount: "50000000" },
  },
  {
    id: "plan_ended",
    label: "Ended 10b5-1 plans",
    note: "Trading plans terminated early (Item 408)",
    params: { rule: "insider.plan_terminated" },
  },
  {
    id: "leadership",
    label: "8-K Leadership",
    note: "Officer and director departures or appointments",
    params: { rule: "company.leadership_change" },
  },
];

export function presetHref(p: ScreenerPreset): string {
  return hashFor("/events", p.params);
}
