// The words the app uses, in plain language. Shown on the Guide page and as
// hover notes wherever a <Term> appears. General background only.

export interface GlossaryEntry {
  id: string;
  term: string;
  /** One sentence, for the hover note. */
  short: string;
  /** A paragraph, for the Guide page. */
  long: string;
  group: "filings" | "people" | "events" | "reading";
}

export const GLOSSARY: GlossaryEntry[] = [
  // ---- the filings --------------------------------------------------------
  {
    id: "form4",
    term: "Form 4",
    group: "filings",
    short: "An insider's report of a trade in their own company's shares, due within two business days.",
    long:
      "Directors, officers and owners of more than 10% must tell the SEC within two business days each time " +
      "they buy, sell, are granted or exercise shares of their company. Form 3 is the first report when someone " +
      "becomes an insider; Form 5 is a yearly catch-up for small or late items. Most of what this app shows " +
      "about insiders comes from these.",
  },
  {
    id: "form144",
    term: "Form 144",
    group: "filings",
    short: "Notice that an insider or large holder plans to sell restricted or control shares.",
    long:
      "Filed on or before the sale when someone close to the company wants to sell shares that are restricted " +
      "(received from the company, not bought on the market) or that they control. It is an intention: some " +
      "notices are never sold in full. The sale itself then shows up on a Form 4.",
  },
  {
    id: "formd",
    term: "Form D",
    group: "filings",
    short: "The notice a company files when it raises money privately, without registering the offering.",
    long:
      "Companies and funds that sell shares or interests to investors without a public offering tell the SEC " +
      "within 15 days of the first sale: how much they are offering, how much has been sold, to how many " +
      "investors, which exemption they rely on, and who their executive officers, directors and promoters are. " +
      "It is filed by private companies and funds as well as by listed ones. The figures are as the filer wrote " +
      "them; the SEC does not check or guarantee them, and an amendment (Form D/A) replaces an earlier statement.",
  },
  {
    id: "lda",
    term: "LDA report",
    group: "filings",
    short: "A report under the Lobbying Disclosure Act: who lobbied for whom, on what, and the money, each quarter.",
    long:
      "Organisations that lobby Congress or federal agencies, and the firms they hire, file a report each quarter " +
      "with the Senate and House. An organisation with its own lobbyists states its expenses, which already include " +
      "what it pays outside firms; each outside firm states the income it got from that client, so the two are never " +
      "added. Amounts are the filers' rounded estimates, and a missing amount means under $5,000 or none reported. " +
      "A report is not evidence of anything about a trade.",
  },
  {
    id: "obligation",
    term: "Contract obligation",
    group: "reading",
    short: "Money the government has committed under a contract, not necessarily money already paid.",
    long:
      "USAspending.gov adds up the obligations of federal contract actions per recipient and fiscal year (the year " +
      "starts on 1 October). An obligation is a commitment that can be changed later, and a negative figure is a " +
      "cancellation. Totals are revised all the time, defense data is published late, and grants and loans are not " +
      "counted here. Companies are matched by name, so work done under another name is missed.",
  },
  {
    id: "rule506",
    term: "Rule 506(b) and 506(c)",
    group: "filings",
    short: "The two most used exemptions for raising private money: 506(b) without advertising, 506(c) with it.",
    long:
      "Rule 506 of Regulation D lets a company sell securities without registering them. Under 506(b) it may not " +
      "advertise the offering and may sell to a limited number of other investors besides accredited ones; under " +
      "506(c) it may advertise but every buyer must be verified as accredited. Funds also cite sections of the " +
      "Investment Company Act (3(c)(1) and 3(c)(7)) to avoid registering as a fund.",
  },
  {
    id: "13d",
    term: "Schedule 13D",
    group: "filings",
    short: "Filed by anyone owning more than 5% of a company who may try to influence it.",
    long:
      "Due within five business days of passing 5% (ten calendar days before February 2024). Item 4 says what the holder intends: to talk to the board, seek seats, " +
      "push for a sale, or nothing in particular. Activist investors file these.",
  },
  {
    id: "13g",
    term: "Schedule 13G",
    group: "filings",
    short: "The short form for a holder of more than 5% who stays passive.",
    long:
      "Index funds and other passive investors who own more than 5% file this shorter form. Switching from a " +
      "13G to a 13D means the holder no longer rules out trying to influence the company.",
  },
  {
    id: "13f",
    term: "Form 13F",
    group: "filings",
    short: "A quarterly list of the US stocks an investment manager with over $100 million held at the quarter end.",
    long:
      "Due 45 days after each quarter ends, so it is always weeks old. It lists long positions in US-listed shares, " +
      "options and some bonds; not short positions, cash or most foreign shares. It says what was held, not when " +
      "it was bought or why. Amendments either restate a report or add holdings it left out. The app reads the " +
      "SEC's quarterly 13F data sets and links each holding to its company by name.",
  },
  {
    id: "position_change",
    term: "New, added, trimmed, closed",
    group: "reading",
    short: "How a manager's share count differs between two quarter ends: not the trades made in between.",
    long:
      "New: held at the later quarter end and not the earlier one. Closed: the reverse. Added or trimmed: the share " +
      "count moved by more than 0.5%; less than that is unchanged. Only two 13F reports are compared, so buying and " +
      "selling inside a quarter is invisible, a stock split is allowed for only where it shows plainly in many " +
      "reports, and a merger or a confidential filing can look like a change.",
  },
  {
    id: "nport",
    term: "Form N-PORT",
    group: "filings",
    short: "A mutual fund's or ETF's monthly list of everything it holds, made public once a quarter.",
    long:
      "Each fund (a series of a fund company) reports its holdings as of each month end; the SEC publishes one " +
      "report per quarter about 60 days later. Unlike a 13F it is per fund, not per manager, and it includes " +
      "short positions and foreign shares. The app reads only stock held in shares from the SEC's quarterly " +
      "N-PORT data sets. The same shares also appear in the fund manager's 13F, so the two must never be added.",
  },
  {
    id: "npx",
    term: "Form N-PX",
    group: "filings",
    short: "A fund's or manager's yearly record of how it voted at shareholder meetings.",
    long:
      "Funds report every proxy vote they cast in the twelve months to 30 June; institutional investment managers " +
      "report only their say-on-pay votes. Filed by 31 August, structured from the 2024 season. Each line states " +
      "the matter, how many shares voted which way, and whether that was for or against management's " +
      "recommendation. The category and wording are the filer's own, and two filers may word one matter " +
      "differently.",
  },
  {
    id: "proxy",
    term: "Contested proxy",
    group: "filings",
    short: "Material from someone other than the board asking shareholders to vote their way.",
    long:
      "Proxy statements ask shareholders how to vote. When someone other than the board files them (forms like " +
      "DFAN14A or PREC14A), there is a fight, usually over board seats.",
  },
  {
    id: "item408",
    term: "Item 408 (10-Q / 10-K)",
    group: "filings",
    short: "The part of a company's quarterly or yearly report that lists insiders' trading plans started or ended.",
    long:
      "Since 2023 companies must say each quarter which directors and officers adopted or ended a 10b5-1 trading " +
      "plan. This app reads the tagged data and flags plans that ended.",
  },
  {
    id: "ptr",
    term: "Periodic transaction report",
    group: "filings",
    short: "A House member's report of stock trades by themselves, their spouse or children, due within 45 days.",
    long:
      "The STOCK Act requires members of Congress to report trades over $1,000 within 45 days. Amounts are " +
      "ranges ($1,001 to $15,000, and so on), not exact figures. The app reads the typed reports filed with the " +
      "House Clerk since 2013; scanned paper reports are listed but not read. Senators file elsewhere and are not " +
      "included yet. Use of these reports is limited by law: not for commercial purposes (5 U.S.C. 13107).",
  },
  // ---- the people ---------------------------------------------------------
  {
    id: "insider",
    term: "Insider",
    group: "people",
    short: "A director, officer or owner of more than 10% of a company, who must report their trades.",
    long:
      "\"Insider\" is the SEC's word for the people who must file Forms 3, 4 and 5. It says nothing about " +
      "wrongdoing: insiders trade legally all the time, inside the rules.",
  },
  {
    id: "ten_percent",
    term: "10% owner",
    group: "people",
    short: "Someone (often a fund) who owns more than 10% of a class of the company's shares.",
    long: "They report trades like directors and officers do, on Form 4.",
  },
  {
    id: "holder",
    term: "Holder (5%+)",
    group: "people",
    short: "A person or fund that filed a 13D or 13G: they own more than 5% of the company.",
    long: "Large holders are usually funds. The percentage shown is the one they reported in the filing.",
  },
  {
    id: "fund",
    term: "Fund manager (13F)",
    group: "people",
    short: "An institution that files Form 13F: asset managers, banks, pension funds, hedge funds, family offices.",
    long:
      "One 13F often covers many funds run by the same firm. Index fund managers (BlackRock, Vanguard, State " +
      "Street) own a little of nearly every company, so they top most holder lists without making any bet on " +
      "a single company.",
  },
  {
    id: "cik",
    term: "CIK",
    group: "people",
    short: "The SEC's number for a company or person that files with it.",
    long:
      "Every filer gets a Central Index Key. Two people with the same name have different CIKs, so this app keeps " +
      "them apart and never merges them.",
  },
  {
    id: "interlock",
    term: "Board interlock",
    group: "people",
    short: "Two companies that share at least one current director or officer on SEC Forms 3, 4 or 5.",
    long:
      "A board interlock exists when the same person (joined by SEC CIK in the registry) is reported as a director " +
      "or officer at two different companies within the last 18 months. Market-wide rankings leave out funds, " +
      "trusts, ETFs and partnerships that file as directors by deputization. Sitting on several boards is routine " +
      "in many industries and is not by itself evidence of coordination.",
  },
  // ---- the events ---------------------------------------------------------
  {
    id: "event",
    term: "Event",
    group: "events",
    short: "A filing, or a group of filings, that matches one of the app's rules (such as a cluster buy).",
    long:
      "Rules are written down in the project and versioned: when a rule changes it gets a new number (\"@2\"), " +
      "so old results can always be reproduced. Each event links to the SEC filings it comes from.",
  },
  {
    id: "cluster",
    term: "Cluster buy",
    group: "events",
    short: "Three or more insiders of one company bought on the open market within ten days of each other.",
    long:
      "Routine yearly buyers and trades under pre-arranged plans are left out. Several insiders choosing to buy " +
      "at the same time is the pattern researchers have most often found worth noticing.",
  },
  {
    id: "plan",
    term: "10b5-1 plan",
    group: "events",
    short: "A schedule of trades set up in advance, which then happen automatically.",
    long:
      "Insiders set these up at a time they hold no inside information. Trades under a plan say less about what " +
      "the insider thinks today; ending a plan early is less usual.",
  },
  {
    id: "sic",
    term: "Industry code (SIC)",
    group: "reading",
    short: "The four-digit code the SEC gives each company for its main line of business.",
    long:
      "The Standard Industrial Classification code is assigned by the SEC when a company registers, and is rarely " +
      "updated. Companies with the same code are alike in broad business, not necessarily competitors, and an old " +
      "code can lag what the company does today. Codes are grouped into divisions A to J (manufacturing, retail, " +
      "finance and so on).",
  },
  {
    id: "8k",
    term: "Form 8-K",
    group: "filings",
    short: "A report of a major event at a company, due within four business days; items say which kind.",
    long:
      "Companies file an 8-K when something important happens: results, a big agreement, a change of auditor, a " +
      "director leaving, a bankruptcy. Each report ticks one or more numbered items (for example 2.02 for results " +
      "and 5.02 for officer and director changes). The app shows the item names; the details are in the filing.",
  },
  {
    id: "delisting",
    term: "Delisting",
    group: "events",
    short: "A company's stock, or one class of its securities, is removed from a stock exchange.",
    long:
      "An exchange files Form 25 when a class of securities stops trading there, and an 8-K Item 3.01 tells " +
      "investors about a delisting notice or a move to another exchange. A Form 25 can concern a warrant or a " +
      "note rather than the common stock. Form 15 ends the duty to file reports with the SEC. We only say what was " +
      "filed; the company may still trade elsewhere.",
  },
  // ---- reading the numbers ------------------------------------------------
  {
    id: "known_on",
    term: "Public on",
    group: "reading",
    short: "The day the SEC made the filing public (US Eastern time): the first day anyone could act on it.",
    long:
      "A trade happens on one day and is reported later. The app always uses the day it became public, so " +
      "nothing is measured with knowledge nobody had yet.",
  },
  {
    id: "then_now",
    term: "Then vs. now",
    group: "reading",
    short: "A company's insider filings as the public could see them at the end of a past day, against what is known today.",
    long:
      "Trades are often reported late, and amendments correct earlier reports weeks later. The ledger keeps every " +
      "version with the moment it became public, so the company page can show a past day exactly as it looked " +
      "then, and list what was filed late, what was corrected (field by field) and whose holdings read " +
      "differently with hindsight. Anything measured with today's corrected history uses knowledge nobody had then.",
  },
  {
    id: "open_market",
    term: "Open-market trade",
    group: "reading",
    short: "A buy (code P) or sale (code S) at the market price, as opposed to grants, gifts or option exercises.",
    long:
      "Insiders receive shares in many ways. Only open-market buys and sales are choices made with their own " +
      "money at the going price, so those are the ones the charts and summaries count.",
  },
  {
    id: "holding_change",
    term: "Change of holding",
    group: "reading",
    short: "How much the trade moved the insider's own stake: shares traded as a share of what they held before.",
    long:
      "A buy of 1,000 shares that leaves the insider with 11,000 raised the stake by 10%; a sale of 1,000 that " +
      "leaves 9,000 cut it by 10%. It is worked out from the \"shares owned after\" figure on the filing, so it is " +
      "blank for a first purchase, when the figure is missing, or when the filing mixes direct and indirect " +
      "holdings. A small trade can be a big step for someone who owns little, and the other way round.",
  },
  {
    id: "suspect",
    term: "Check filing",
    group: "reading",
    short: "The trade's size or price does not fit the company, so the filing probably has a typo.",
    long:
      "Some filings carry slips such as an extra zero or a count in the wrong unit. A row is marked when it " +
      "trades more shares than the company had outstanding at its latest quarterly count before the filing (or " +
      "leaves the insider over one and a half times that count); when it is worth $10 million or more but some " +
      "of the filing's rows are impossible amounts; when it is worth $10 million or more and its " +
      "price is over five times above or below the median of the same company's other open-market trades in the " +
      "year before; when it is worth $10 million or more and, if you have loaded a price file, its price is over " +
      "three times above or below the market close around the trade day; or when it is worth over $1 billion and " +
      "there is no share count, other trades or market price to check it against. It stays in the list with the figures as filed, but its dollar value is not used for sorting or " +
      "the dollar filters. Open the filing to see what it really says.",
  },
  {
    id: "vs_market",
    term: "vs market",
    group: "reading",
    short: "The stock's change minus the S&P 500's (SPY) change over the same days.",
    long:
      "A stock that rose 10% while the market rose 12% did 2% worse than the market. Measured from the first " +
      "closing price after the filing became public, over 1, 3, 6 and 12 months of trading days.",
  },
  {
    id: "log_loss",
    term: "Prediction error (log loss)",
    group: "reading",
    short: "How far a model's chances were from what happened; lower is better.",
    long:
      "Each case gets a chance from the model, such as 30%. Log loss adds up how surprised the model was by what " +
      "actually happened, punishing confident wrong answers hardest. The Research page shows how much less of " +
      "it a model made than a simpler one (\"skill\"): +10% means 10% less prediction error.",
  },
  {
    id: "calibration",
    term: "Calibration",
    group: "reading",
    short: "Whether a model's chances can be read at face value: of cases given 30%, about 30% happen.",
    long:
      "Cases are sorted into ten equal groups by the chance the model gave, and each group's average chance is " +
      "compared with how often the outcome happened. ECE (expected calibration error) is the average gap; the " +
      "registered limit is 0.02, two percentage points.",
  },
  {
    id: "yardstick",
    term: "Yardstick",
    group: "reading",
    short: "Any company, starting on the first trading day of any month: what \"ordinary\" looks like.",
    long:
      "Most single stocks trail the index in most years, because a few very large winners lift it. So a typical " +
      "result is below zero even when nothing happened. Each kind of filing should be compared with the " +
      "yardstick, not with zero.",
  },
  {
    id: "receipt",
    term: "Receipt",
    group: "reading",
    short: "The link to the original filing on sec.gov (or the House Clerk's site) that a fact comes from.",
    long: "Everything shown can be checked against its source. If something looks wrong, open the receipt.",
  },
];

export const TERM: Record<string, GlossaryEntry> = Object.fromEntries(GLOSSARY.map((g) => [g.id, g]));

export const GROUPS: { id: GlossaryEntry["group"]; title: string }[] = [
  { id: "filings", title: "The filings" },
  { id: "people", title: "The people" },
  { id: "events", title: "The events" },
  { id: "reading", title: "Reading the numbers" },
];
