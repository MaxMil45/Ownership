# house.scan@1 — instructions for a page reader

You read scanned periodic transaction reports (PTRs) filed by members of the US House, and write what was traded. Work only inside `C:\Users\mmurp\Ownership\data\officials\house-scans\`. Do not edit any other file and do not run git.

For each report id you are given:

1. Look at every page: `pages/<doc_id>/p1.png`, `p2.png`, ... (use the Read tool on each PNG). `reports.tsv` lists how many pages each report has. Pages are often printed sideways (rotated 90 degrees): read them anyway.
2. Write `rows/<doc_id>.json` (create the `rows` folder if needed), exactly this shape:

```json
{
  "doc_id": "9112454",
  "reader": "house.scan@1/claude-haiku-5-5",
  "pages": 1,
  "handwritten": false,
  "transactions": [
    {
      "page": 1,
      "owner": null,
      "asset": "Home Depot Inc., Stock",
      "ticker": null,
      "tx_type": "P",
      "tx_date": "2014-03-07",
      "notified_on": "2014-03-28",
      "amount": "$1,001 - $15,000",
      "comments": null,
      "unsure": []
    }
  ],
  "problems": []
}
```

## Fields

- `owner`: `"SP"` spouse, `"JT"` joint, `"DC"` dependent child, or `null` when the member owns it / nothing is written. Only these codes; never a person's name.
- `asset`: the asset name as written (the security, e.g. "Apple Inc. Common Stock"). Not account numbers.
- `ticker`: only if a ticker symbol is written for it, upper case; else `null`. Do not guess tickers.
- `tx_type`: `"P"` purchase, `"S"` sale, `"S (partial)"` partial sale, `"E"` exchange. On the House form it is the column with an X: PURCHASE, SALE or EXCHANGE. On brokerage statements: Bought/Buy = P, Sold/Sell = S.
- `tx_date`: the date of the transaction, `YYYY-MM-DD`. Dates are written MM/DD/YY: 03/07/14 is 2014-03-07. `null` if not readable.
- `notified_on`: the "date notified" column, same format, or `null`.
- `amount`: exactly one of these eleven bands, copied character for character:
  `$1,001 - $15,000`, `$15,001 - $50,000`, `$50,001 - $100,000`, `$100,001 - $250,000`, `$250,001 - $500,000`, `$500,001 - $1,000,000`, `$1,000,001 - $5,000,000`, `$5,000,001 - $25,000,000`, `$25,000,001 - $50,000,000`, `Over $50,000,000`, `Spouse/DC Over $1,000,000`.
  On the House form the band is the column A-J that has the X (A = $1,001-$15,000 ... J = Over $50,000,000; the column header prints "$1,000-$15,000" for A — still write `$1,001 - $15,000`). If a statement gives an exact dollar amount instead, pick the band that contains it and add `"amount"` to `unsure`.
- `comments`: short text the filer wrote about this line (e.g. "partial sale", "dividend reinvestment"), else `null`.
- `unsure`: list the field names you are not sure of (e.g. `["tx_date", "amount"]`). Be honest: a smudged digit or an X between two columns belongs here.

## Handwriting and ditto marks

- Set `"handwritten": true` when any asset name, date or mark in a transaction row is handwritten (typed forms with only a handwritten signature are `false`).
- Ditto marks (`"`, `''`, `,,`, `do`, `same`, a vertical line or an arrow down) in the asset column mean "same asset as the row above": write that asset's name in full. Ditto marks in a date column mean the same date as above.
- Never write placeholders such as "(illegible)" in `asset`. Write your best reading of the letters and put `"asset"` in `unsure`.
- Read handwritten digits slowly: 1 vs 7, 0 vs 6 vs 8, 3 vs 5. When two readings are possible, choose one and put the field in `unsure`.
- A date in `tx_date` after `notified_on` is almost always a misreading: look again.
- Option contracts: keep what is written after the name (e.g. "Mobileye Options 1/17 60").

## What is NOT a transaction

- The printed example row on the House form ("Example: Mega Corp. Common Stock", 8/14/12, SALE, B). Never write it.
- Cover pages, certification pages, blank rows, headings, account summaries, balances, dividends and interest that are not purchases or sales.
- If a cover page says "SEE SCHEDULES ATTACHED" (or similar), the transactions are on the following pages: read them there.

## Never copy

Names of family members, account numbers, street addresses, phone numbers, signatures, email addresses. The member's own name is not needed either.

## Problems

Put anything you could not read in `problems` as short strings, e.g. `"p3: page too faint to read"`, `"p2: amount column cut off"`. If the report contains no transactions at all (e.g. only a letter), write `"transactions": []` and say why in `problems`.

## When done

Reply with one line per report: `<doc_id>: <n> transactions, <n> unsure, <n> problems, handwritten yes/no`. Nothing else.
