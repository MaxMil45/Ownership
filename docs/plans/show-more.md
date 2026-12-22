# Show more, add a little more (written 2026-12-20)

The maintainer's goal: get the information out there. We already hold more joined-up ownership data
than most competing products (OpenInsider, WhaleWisdom, Fintel, HedgeFollow, Quiver, Capitol Trades,
TipRanks, GuruFocus, Dataroma), but much of it never reaches a page, and the pages lack the screeners,
rankings, sorting, export and network views those products have. Decided 2026-12-20:

- Wave A (present what we hold) in full, mixed with the Wave B sources (new free public data) that
  feed it. Wave C (more Lab strategies) later.
- Picks and grades stay on the Lab page only (ADR 0018 unchanged).
- One worker per topic, in order; each topic is its own branch, reviewed, checked and merged before
  the next starts.

## Order

| # | Topic | Branch | Kind |
|---|-------|--------|------|
| 1 | DONE 2026-12-20. Market-wide insider screener: biggest open-market buys/sells, role/amount/date filters, routine and plan trades marked, sortable columns, CSV export, saved screens; Screener sort | `feat/insider-screener` | A1 |
| 2 | DONE 2026-12-20. Company page context: industry (SIC) and peers, financials summary, delisting status, 8-K item timeline, company-level proxy fights, Form 144 notices, 10b5-1 plans | `feat/company-context` | A5 |
| 3 | DONE 2026-12-20. Form D: private raises and their related persons (new affiliations), on company and person pages | `feat/form-d` | B (ADR first) |
| 4 | DONE 2026-12-20. Network page: multi-hop person/company/fund graph, relationships drawn, board interlocks from Form 3/4 roles (+ Form D related persons) | `feat/network` | A2 |
| 5 | DONE 2026-12-21. Congress rankings: most bought/sold tickers, sectors, self/spouse filter, committees beside trades, `since` filter | `feat/congress-rankings` | A3 |
| 6 | DONE 2026-12-21 (ADR 0020; the first lobbying sweeps beyond 2026 Q3 are the maintainer's). Lobbying (Senate LDA) and federal contracts (USAspending) per company, next to Congress trades | `feat/lobbying-contracts` | B (ADR first) |
| 7 | DONE 2026-12-22. Funds: fund search, quarter-to-quarter compare, cross-company biggest new positions/adds | `feat/fund-moves` | A4 |
| 8 | DONE 2026-12-22 (ADR 0021). N-PX: how funds voted, on fund and company pages (structured from 2024) | `feat/npx-votes` | B (ADR first) |

Not doing (earlier decisions): short interest, FEC donor data, Senate trades (until M4).
