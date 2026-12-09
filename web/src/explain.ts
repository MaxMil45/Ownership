// What a kind of trade or event usually means, in plain words. General
// background, the same for everyone: never a claim about why one person
// traded (the filings do not say).

export const EXPLAIN: Record<string, { title: string; text: string }> = {
  buy: {
    title: "Open-market buy (code P)",
    text:
      "The insider bought shares at the market price with their own money. Insiders get shares in many ways " +
      "(pay, options, grants), so a purchase is a choice to add more. It is rarer than selling and is often " +
      "read as confidence in the company, though it promises nothing about the share price.",
  },
  sell: {
    title: "Open-market sale (code S)",
    text:
      "The insider sold shares at the market price. Insiders sell for many reasons that have nothing to do " +
      "with the company's prospects: taxes on shares they were paid with, buying a house, spreading their " +
      "money. Much of their wealth is in one stock, so steady selling is normal. Sudden or unusually large " +
      "selling stands out more, and selling by several insiders at once more still.",
  },
  plan: {
    title: "10b5-1 plan",
    text:
      "A schedule of trades the insider set up in advance, at a time they had no inside information; the " +
      "trades then happen automatically. Since 2023 a plan must wait at least 90 days before its first trade. " +
      "Trades under a plan say less about what the insider thinks today.",
  },
  cluster: {
    title: "Cluster buy",
    text:
      "Three or more insiders of the same company bought within ten days of each other. Several people with " +
      "the best view of a company deciding to buy at the same time is the pattern researchers have most often " +
      "found worth noticing. Routine yearly buyers and plan trades are left out.",
  },
  planned_sale: {
    title: "Planned sale (Form 144)",
    text:
      "Notice that an insider or large holder intends to sell restricted or control shares, filed on or before " +
      "the sale. It is an intention: some notices are never sold in full. \"Routine\" means the same seller has " +
      "filed one most months; \"first in a year\" is the less usual case.",
  },
  plan_ended: {
    title: "10b5-1 plan ended",
    text:
      "A company reported that an insider ended a pre-arranged trading plan. Ending a plan early, especially " +
      "before any trade under it, is unusual and can mean the insider's view changed.",
  },
  new_13d: {
    title: "New 13D",
    text:
      "Someone now owns more than 5% of a class of the company's shares and may want to influence it (change " +
      "the board, push for a sale). Item 4 of the filing says what they plan. Passive investors file the " +
      "shorter 13G instead.",
  },
  passive_to_active: {
    title: "Passive to active",
    text:
      "A holder who had filed as a passive investor (13G) now files a 13D: they no longer rule out trying to " +
      "influence the company.",
  },
  proxy_contest: {
    title: "Proxy contest",
    text:
      "Someone other than the board is asking shareholders to vote their way, usually for their own board " +
      "candidates. These are public fights over who runs the company.",
  },
  fund_new_position: {
    title: "New 13F position",
    text:
      "An institutional investment manager reported a material equity stake (at least $25M and 1% of its 13F " +
      "equity portfolio, $250M+, or 2%+ of a single-class company) that it did not report the prior quarter. " +
      "13F filings show quarter-end long shares only, filed up to 45 days after quarter end.",
  },
  fund_exit: {
    title: "13F exit",
    text:
      "An institutional manager stopped reporting a material equity stake it held the prior quarter. " +
      "Delistings, mergers, and combination-report restructurings are filtered out, though an omitted position " +
      "can still reflect SEC confidential treatment rather than a sale.",
  },
  fund_big_change: {
    title: "13F big change",
    text:
      "An institutional manager increased an existing equity stake by at least 50% or cut it by at least 50% " +
      "quarter over quarter (split-adjusted, at least $25M estimated change at quarter-end price).",
  },
  leadership_change: {
    title: "Officers or directors (8-K Item 5.02)",
    text:
      "The company told the SEC, on Form 8-K, about a change among its directors or senior officers: someone " +
      "leaving, elected or appointed, or a change in their pay arrangements. The item covers all four, and many " +
      "are pay changes or annual-meeting elections; open the filing to see which. Only companies whose insiders " +
      "file Forms 3/4/5 are shown.",
  },
  price_line: {
    title: "The price line",
    text:
      "When market prices are loaded (oe prices-import), the line is the stock's daily closing price, adjusted " +
      "for splits and dividends, and each trade sits on the close of its day; the hover note still shows the " +
      "price the insider reported. Without market prices, the line is the average price insiders reported each " +
      "day they traded: it has gaps and is not adjusted for splits.",
  },
  filing_date: {
    title: "Filing date only",
    text:
      "Filings before October 2026 come from the SEC's quarterly data sets, which give the day a filing was made " +
      "but not the time. Newer ones carry the exact time the SEC accepted them.",
  },
};

/** The explanation for an event's rule, if there is one. */
export function explainRule(ruleId: string): { title: string; text: string } | undefined {
  const family = ruleId.split("@")[0];
  const key: Record<string, string> = {
    "insider.cluster_buy": "cluster",
    "insider.planned_sale": "planned_sale",
    "insider.plan_terminated": "plan_ended",
    "activist.new_13d": "new_13d",
    "activist.passive_to_active": "passive_to_active",
    "activist.proxy_contest": "proxy_contest",
    "fund.new_position": "fund_new_position",
    "fund.exit": "fund_exit",
    "fund.big_change": "fund_big_change",
    "company.leadership_change": "leadership_change",
  };
  const k = family ? key[family] : undefined;
  return k ? EXPLAIN[k] : undefined;
}
