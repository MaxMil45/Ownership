# Plan: unified web UI workspace

Written 2026-12-13 after user feedback ("Everything is so separate now and does not help the user who is trying to look at it. Draw inspiration from similar apps and put those UI changes in").

## What was fragmented

1. **Nine flat top-level nav tabs** (`Home`, `Latest events`, `Companies`, `Congress`, `What happened after`, `Research`, `Review`, `Data health`, `Guide`) plus seven sub-pages made the app feel like 16 disconnected tools instead of one ownership workspace.
2. **Dead search bar**: typing a ticker, company, fund, or person gave no live feedback until submitting and navigating to `/search` for a second click.
3. **No watchlist**: users had no way to pin companies or investors they follow and see their combined filings in one feed.
4. **Brochure home page**: the bottom of Home spent screen space on six static explanation cards instead of actionable screener presets, a watchlist, and a unified feed that includes Congress.
5. **12-card vertical wall on Company pages**: every company loaded all 12 cards (insiders, price chart, Then vs. now, 13D/G+13F+insider holder view, 13F funds, N-PORT mutual funds, ownership over time, Congress, monthly flow, insider table, trade table, events) stacked vertically and fetched all holder endpoints upfront even before the user looked at them.
6. **Split research pages**: "What happened after" (`/history`) sat apart from the Research tab strip (`/research`, `/studies`, `/models`).

## Design inspiration & changes

Drawing on workflow patterns from Koyfin (instant command search, tabbed company workspace, KPI strip), OpenInsider (one-click filing screener presets, dense scannable activity stream), WhaleWisdom (pinned watchlist, dedicated Holders & Funds tab), Capitol Trades (Congress integrated directly into the unified feed), and BamSEC (fast keyboard-first lookup):

1. **Consolidated navigation (`App.tsx`, `Research.tsx`, `History.tsx`)**: five primary hubs (`Home`, `Screener`, `Companies`, `Congress`, `Research` — now uniting `What happened after`, `Prediction research`, `Studies`, and `Earlier models` in one tab strip) plus a compact `More` menu on the right for `Review`, `Data health`, `Guide`, and `Settings`. All 16 hash routes remain 100% compatible.
2. **Live command-palette typeahead search (`SearchBox.tsx`)**: debounced parallel company + investor/member suggestions right inside the search box, keyboard navigation (`/` or `Ctrl+K` to focus, `↑`/`↓` + `Enter` to jump straight to a Company or Profile, `Esc` to close).
3. **Local browser watchlist (`watchlist.ts`)**: `localStorage`-backed watchlist for companies and investors/members (zero server state, stays on this computer), with one-click `☆ Watch` / `★ Watching` toggles on Company and Profile pages and a live Watchlist feed + quick-jump bar on Home.
4. **Unified Command Center Home (`Overview.tsx`)**: compact header + instant search + watchlist pills, 7-day pulse (`Digest`), and a two-column workspace combining a unified activity feed (**All · Watchlist · Cluster buys · Planned sales · Activist · Funds · Congress**) with a sidebar of **Watchlist**, **Quick Screener Presets**, and **Insider Flow**.
5. **Tabbed Company Workspace (`Company.tsx`)**: clean company header with Watch toggle and KPI summary strip, plus URL-synced tabs (`Overview`, `Insiders`, `Holders & Funds`, `Events & Congress`, `All`). Holder/fund components mount lazily when `Holders & Funds` or `All` is open, halving initial Company page API calls.
6. **Screener presets (`Events.tsx`)**: one-click OpenInsider-style preset chips above the filter bar for the highest-signal screens.

## Guardrails

- Every color rule in `web/src/styles.css` uses the WCAG 2.2 AA `-text` / surface tokens verified by `web/src/contrast.test.ts`.
- All existing routes, bookmarks, keyboard focus management, and receipts remain intact.
- Facts and receipts only; never buy/sell recommendations.
