# Ownership Engine web app

A local app (TypeScript, React, Vite) that reads the `oe serve` API on this computer: an overview with charts, every event with filters and SEC receipts, and a name lookup. It sends nothing anywhere else, keeps its token in this browser's storage only, and links only to sec.gov and the House Clerk's disclosure site.

## Run it

From the repository folder:

```powershell
.\scripts\start.ps1
```

That builds this app, serves it from `oe serve` at <http://127.0.0.1:8730> and opens it signed in. Nothing else is needed.

## Work on it (live reloading)

In one terminal (from the repository folder, after `oe db-migrate` and `scripts\update.ps1` have filled the database):

```powershell
& $oe serve --allow-origin http://127.0.0.1:5173
```

In another:

```powershell
cd web
npm install      # once
npm run dev
```

Open <http://127.0.0.1:5173>, go to Settings, paste the token `oe serve` printed (also in `data\serve\token.txt`), and save.

## Build tools

Vite 8 and React plugin 6 must be upgraded together. The production build keeps the browser targets from Vite 6. Keep scripts and styles in local files so the server can continue to enforce its content security policy.

## Commands

| Command | What it does |
| --- | --- |
| `npm run dev` | dev server on 127.0.0.1:5173 |
| `npm run build` | type check, then a production build in `dist/` |
| `npm run typecheck` | type check only |
| `npm test` | unit tests (formatting, links, filters, chart sums) |

## Layout

- `src/api.ts`: typed client for `/v1/events`, `/v1/events/counts`, `/v1/flow`, `/v1/status`, `/v1/lookup`, `/v1/company`, `/v1/companies`. Built (served by `oe serve`), it uses the same address and the login cookie; in development, the token pasted in Settings (kept in localStorage).
- `src/pages/`: Overview, Events, Companies, Lookup, Settings. Filters and the looked-up name live in the address (`#/events?ticker=TSLA`), so a view can be bookmarked.
- `src/charts.tsx`: the monthly charts; `src/TradeChart.tsx`: the price insiders traded at with every buy and sale marked. SVG, no charting library.
- `src/pages/History.tsx`: what happened after each kind of filing, insiders' track records (needs `oe prices-import`).
- `src/insights.ts`: the plain-English patterns (facts counted from the trades, never why); `src/explain.ts`: what each kind of trade and event usually means.
- `src/styles.css`: the dashboard's palette (light and dark by system setting).

Text from filings is shown through React (escaped); a link is made only when `safeUrl` accepts it.
