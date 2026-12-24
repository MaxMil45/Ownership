# Clearer layout of the web app (2026-12-23)

Asked for by the maintainer: look at the app, improve how information is laid out, found and shown. No new data and no new claims; the same facts, easier to reach.

## What was wrong

- Fifteen links in the top bar, all with equal weight.
- Long company pages: every row of every table, empty cards for things a company has none of, and no way to jump to a section.
- Names in capitals, 8-K item codes, and party or seat codes shown as filed.
- The home page's "latest" list was almost only planned sales, which outnumber everything else each day, and a busy company filled a whole card.
- Buying and selling per month left out the months without a trade, so two bars side by side could be years apart.
- Cluster buys showed a ticker and no company name.
- With the server or database stopped, every card showed its own error.

## What was done

- **Finding things**: six main links, two menus (*Analysis*, *More*), the search box in the same row on every page.
- **Company page**: the headline figures open their section; tabs stay in view with links to the sections on the page; what the filings show and the latest events come first; tables show ten rows and "Show all N"; what a company has none of is one line.
- **Words**: names filed in capitals are put in ordinary case for display (the filed spelling on hover, the data unchanged); terms and codes in words; a page's glossary words are folded away until asked for.
- **Home**: one line per name, different companies in each card, and a mixed list of latest filings (two rows of each kind).
- **Charts**: empty months are kept, so the time axis is true.
- **API**: `GET /v1/events` fills a missing `issuer_name` from the company directory (`query_events`); an event's own name is never replaced.
- **Stopped server**: one message, and the page comes back by itself.

## Not done

- One subject page for a company and its people (a person's trades open on another page).
- Remembering the chosen range, tab and columns between visits.
- House asset codes (`[ST]`, `[OP]`) in words in the long trade lists.
