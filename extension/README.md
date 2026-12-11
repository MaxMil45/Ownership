# Ownership Engine browser extension

Looks up people, funds, companies and tickers in your own Ownership Engine:
`oe serve` running on this computer. Chrome and Edge (Manifest V3). First
version: lookups, and marking names on a page when you ask.

## Install (once)

1. Build it: `.\scripts\start.ps1` does it, or by hand:

   ```powershell
   cd extension; npm ci; npm run build
   ```

2. Open `chrome://extensions` (Edge: `edge://extensions`), turn on
   **Developer mode**, click **Load unpacked** and pick `extension\dist`.
3. Right-click the toolbar icon, **Options**, and paste the token from
   `data\serve\token.txt` in the repository folder. **Check and save**
   tests it against `oe serve`.

After a rebuild, click the reload arrow on the extension's card.

## Use

- **Toolbar popup:** type a name or ticker.
- **Right-click:** select a name on any page, then "Look up ... in
  Ownership Engine". Opens a results tab.
- **Address bar:** type `oe`, a space, then a name or ticker, and press Enter.
- **Find on this page:** the popup's **Find people and companies on this page** button underlines the names and tickers on the page that have exactly one clear match in your data. Hover over one, or Tab to it, for a card (who they are, their last trade, **Open profile**); Escape closes it. Click the button again to remove the marks. A name needs two full words; many ordinary names have exactly one filer, so the card asks you to check it is the same person. Tickers are recognised only as `$TSLA` or `(NASDAQ: TSLA)`.
- **Always on for a site:** in the options, **Mark names on a page**, add a site such as `reuters.com`. The browser asks you to allow that site; remove it there at any time.

Results list companies (with their latest events), people and funds (who
they are in the filings, their latest trade) and members of Congress (their
latest trades), each linked to the source filing. **Open profile**, **Open
company** and **Search in the app** open the web app at that page, already
signed in for the current run of `oe serve` (`GET /v1/app-link`).

## What it can see and send

- It reads a page only when you click the popup button, or on sites you added.
  The text stays in the browser: only candidate names and tickers (at most 300
  of each) go to `oe serve` on this computer, sent by the background worker,
  which alone holds the token. The right-click menu gets only the text you
  selected.
- Permissions: `storage` (the token and address), `contextMenus`, `activeTab`
  and `scripting` (to run the scanner on the page you clicked), and
  `http://127.0.0.1/*` and `http://localhost/*` (to reach `oe serve`). Other
  sites are an optional permission (`https://*/*`) that the browser asks for
  one site at a time; none is granted at install.
- The token is kept in the browser's local extension storage (never synced)
  and sent only to 127.0.0.1 or localhost; the options refuse any other
  address. Text from filings is put on the page as text, never as HTML, and
  only sec.gov and House Clerk links are made.

## Develop

```powershell
npm test           # the pure helpers in src/text.ts
npm run typecheck
npm run build      # tsc into dist/, then build.mjs copies static/ and draws the icons
```

`src/chrome.d.ts` declares the few extension APIs used, by hand, so the build
needs only TypeScript and Vitest. Not yet: Firefox, and pages that add text after they load (the scan
reads the page as it is when you click).

`src/find.ts` finds candidates and `src/scan.ts` is the content script; `build.mjs`
joins them into one classic `dist/scan.js`. To try the scanner without loading the
extension: `python -m http.server 8750 --bind 127.0.0.1` in `extension/`, start
`oe serve --allow-origin http://127.0.0.1:8750`, and open
`http://127.0.0.1:8750/test-pages/news.html#token=<token>&api=http://127.0.0.1:8730`,
then run `__runScan()` in the page's console.

## Checklist for loading it in Chrome or Edge (maintainer)

**Checked 2026-12-11 in a real Microsoft Edge 158** (headless, the unpacked `dist` loaded through the DevTools `Extensions.loadUnpacked`, against the real database): the extension loads and its background worker runs; the options page saves the token ("Saved. Connected: 2,638,349 filings"); the popup finds Elon Musk; the scan (what the popup button runs) underlined 11 items on the invented news page (7 names, 4 tickers) and left the text box alone, with the message "11 underlined (7 names, 4 tickers)"; keyboard focus on a mark shows the card, Escape hides it; **Open profile** opened the app on Musk's profile signed in; a second scan removed every mark. **Not checked** (they need a person at the screen): the right-click menu, the `oe` address-bar keyword, the popup window itself (it was opened as a page), and step 5 (the site permission prompt). Note: Chrome and Edge no longer accept `--load-extension` on the command line; load it by hand (`chrome://extensions`, Developer mode, Load unpacked).


1. Load `extension\dist`, paste the token in the options, **Check and save**.
2. Popup: type `Elon Musk`, see a result. Right-click a selected name: a results tab opens. Address bar: `oe Nancy Pelosi`.
3. Open any news page that names public figures, click the toolbar icon, then **Find people and companies on this page**: marks appear and a message shows how many. Tab to a mark: the card shows; Escape closes it; **Open profile** opens the app signed in.
4. Click the button again: the marks go. A page like `chrome://extensions` says it cannot be scanned.
5. Options, add a site (for example `reuters.com`): Chrome asks for permission; reload a page of that site: marks appear by themselves. Remove the site: the permission and the automatic run are gone.
