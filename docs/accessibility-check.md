# Screen-reader check (10 steps, about 20 minutes)

The automated checks cover what a program can measure: every text colour against its background in both themes (`web/src/contrast.test.ts`, `extension/src/contrast.test.ts`, WCAG AA 4.5:1), labels on every form field, keyboard focus on every control. What they cannot tell is whether the app makes sense when it is **heard**. That needs a person and a real screen reader. This is the script.

## Before you start

- Start the app: `.\scripts\start.ps1` (a loaded database, so pages have content).
- **Narrator** is built into Windows: **Ctrl + Windows + Enter** turns it on and off. Its key, written *Narrator* below, is **Caps Lock** (or Insert). In a web page it starts in *scan mode*: **H** moves to the next heading, **D** to the next landmark, **Tab** to the next link or control, **Caps Lock + Space** turns scan mode off and on.
- **NVDA** (free, <https://www.nvaccess.org>) works too: the same **H**, **D** and **Tab**; **Insert + F7** lists the page's headings, links and landmarks.
- Use Edge or Chrome. Turn the speech rate down if it is too fast (Narrator: *Narrator* + Minus).

For each step, write **pass** or what you heard instead in the table at the end. "Hear" means roughly these words; the exact wording of the screen reader does not matter.

## The steps

1. **Skip link.** Open the app's home page and press **Tab** once. *Hear:* "Skip to content, link". Press **Enter**, then **Tab** again. *Pass if* focus is now in the page's content, not back in the top bar.

2. **Landmarks and headings.** On the home page press **D** a few times. *Hear:* "Main navigation" (the top bar's links) and "main" (the content). Then press **H** repeatedly. *Pass if* every section of the page is announced as a heading, in a sensible order, starting with the page title.

3. **Search.** **Tab** to the search box. *Hear:* "Search people, funds, companies and tickers, edit". Type `Tesla` and press **Enter**. *Pass if* the Search page's title is read out by itself after the page changes (focus moves to the new page), and the results are reached with **H** (companies, then people and funds).

4. **A company page.** Open Tesla. Press **H** through the page. *Pass if* every card (In short, Who holds it, the trade chart, Then vs. now, events) is a heading and you can tell from the headings alone what each part is.

5. **The trade chart.** **Tab** into the trade chart. *Hear:* "Insider trade prices with each buy and sale marked…" then, on each further **Tab**, one marker such as "Elon Musk sold $… on 2022-…, link". *Pass if* each marker names a person, buy or sale, an amount and a day, and the axis numbers are **not** read one by one.

6. **Months chart (home page, buying and selling).** **Tab** to the buying-and-selling chart and use the **left and right arrow keys**. *Hear:* the month and its figures each time you move. *Pass if* each month is announced without having to move the mouse.

7. **Paging a list.** Open **Latest events**, **Tab** to "Older" at the bottom and press **Enter**. *Hear:* something like "51 to 100 of …" without moving focus. *Pass if* you are told that the list changed and where you are in it.

8. **A filing.** On any event, **Tab** to a filing number and press **Enter**. *Pass if* the new page's title is read, and with **H** you reach "When it became public", "Where this copy comes from", "What it says" and "Events that cite it" (and "Amendments" when the filing has any). On the small ↗ link beside a filing number elsewhere, *hear:* "<number> on sec.gov, link".

9. **Then vs. now.** On a company page, in the Then vs. now card, choose a past date. *Hear* a one-sentence summary (rows public then, late filings, corrections) read by itself, without moving focus. *Pass if* the tables under it have column headers that are read with each cell (in a table, use Ctrl + Alt + arrow keys).

10. **Data health and errors.** Open **Data health** from the *More* menu in the top bar. *Pass if* each source's line says how recent it is in words, not only by a colour. Then stop the database (`docker stop oe-postgres`), reload the page, and *pass if* an error message is read; start it again with `docker start oe-postgres`.

## Results

| Step | Result (pass, or what you heard) |
| --- | --- |
| 1 Skip link | |
| 2 Landmarks and headings | |
| 3 Search | |
| 4 Company page | |
| 5 Trade chart | |
| 6 Months chart | |
| 7 Paging | |
| 8 Filing page | |
| 9 Then vs. now | |
| 10 Data health and errors | |

Screen reader and version: ______  Browser: ______  Date: ______

Send the table back (or paste it into an issue); every "fail" becomes a fix with a test where one is possible.
