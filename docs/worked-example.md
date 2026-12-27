# Worked example (fictional filings)

> **Fictional data:** The company, people, ticker, CIKs, accession numbers, dates, and share counts below are completely fictional. The screenshots are rendered by the real local web app (`web/`) from static mock API responses to show how the point-in-time ledger, amendments, and coverage reporting work before you install anything.

Suppose CEO and director **Mara Lindholm** files a Form 4 for **Northwind Valve Technologies Inc. (`NWVT`, CIK `9000101`)** on **2026-03-16** reporting a **2026-03-13** open-market purchase plus two indirect trust holdings (one in Common Stock, one in Class B Common Stock). On **2026-03-24**, she files a partial **Form 4/A** that corrects only the direct purchase row and does not repeat the two trust holding rows. Meanwhile, one older insider filing in the three-year window is missing full XML details.

| Question | What the app shows | Source filing & public date |
| --- | --- | --- |
| Balance knowable on **2026-03-17** (direct Common Stock) | **8,200 shares** after buying 1,200 shares at $18.45 on 2026-03-13 | Form `4` `0009000101-26-000012`, row 1 (public **2026-03-16**, 17:08 ET) |
| Balance knowable on **2026-03-25** after amendment (direct Common Stock) | **8,500 shares** after the Form 4/A revises the 2026-03-13 purchase to 1,500 shares at $18.45 | Form `4/A` `0009000101-26-000019`, row 1 (public **2026-03-24**, 16:42 ET; replaces `0009000101-26-000012` row 1) |
| Untouched indirect trust holding, same share class | **4,000 shares** (`Common Stock · owned indirectly · By Cedar Family Trust · Form 4 holding`), kept visible and marked *not repeated in the later filing of 2026-03-24* | Form `4` `0009000101-26-000012` (as of 2026-03-13, public **2026-03-16**) |
| Untouched indirect trust holding, separate share class | **2,500 shares** (`Class B Common Stock · owned indirectly · By Pine Voting Trust · Form 4 holding`), kept on its own line and never summed with Common Stock | Form `4` `0009000101-26-000012` (as of 2026-03-13, public **2026-03-16**) |
| Coverage line & missing-detail gap | *"The insider count comes from 4 SEC Form 3, 4 and 5 filings made public in the last three years (newest 2026-03-24). **1 is missing details, so the insider list may be incomplete.** Filings not loaded here are not counted."* | 4 loaded filings: Mara Lindholm (`4` and `4/A`), director Devon Alverez (`0009000101-26-000007`, public **2026-02-18**, 3,100 direct shares), and CFO Sora Takahashi (`0009000101-25-000004`, public **2025-11-06**, 1,800 direct shares; missing full XML details) |

## 1. Earlier date: balance knowable on 2026-03-17 (`Then vs. now`)

Replaying **2026-03-17** keeps what the public could actually know by the end of that New York day: Mara Lindholm's direct balance stood at **8,200 shares** from Form 4 `0009000101-26-000012` (public 2026-03-16). Underneath, **Corrected later** and **Holdings on that day: then and now** flag that Form 4/A `0009000101-26-000019` (public 2026-03-24) later changed that balance to **8,500 shares**.

![Then vs. now replay for fictional Northwind Valve Technologies Inc. (NWVT) on 2026-03-17 showing Mara Lindholm's original Form 4 (0009000101-26-000012, public 2026-03-16) with 1,200 shares bought at $18.45 on 2026-03-13 and 8,200 shares held after, alongside Corrected later and Holdings on that day comparing 8,200 then against 8,500 after Form 4/A 0009000101-26-000019 became public on 2026-03-24.](images/worked-example-1-earlier-date.png)

## 2. Later date: Form 4/A receipt and field-by-field diff (public 2026-03-24)

Every accession number opens its filing receipt. Here Form 4/A `0009000101-26-000019` records its New York acceptance time (**2026-03-24 at 16:42**), links to the original Form 4 (`0009000101-26-000012`, public **2026-03-16 at 17:08**), and lists each changed field (`shares: 1,200 → 1,500` and `holding after: 8,200 → 8,500`) without overwriting the earlier row.

![Filing receipt for fictional Form 4/A 0009000101-26-000019 (public 2026-03-24 at 16:42 New York time) amending Form 4 0009000101-26-000012 (public 2026-03-16 at 17:08 New York time), showing 1 row changed for Mara Lindholm (shares 1,200 to 1,500 and holding after 8,200 to 8,500 on trade date 2026-03-13) and row 1 linked back to the original filing.](images/worked-example-2-amendment-receipt.png)

## 3. Company holders: untouched trust/class rows and a missing-detail gap (`Who holds it`)

In **Who holds it**, Mara Lindholm's direct line updates to **8,500 shares** (`newest`), while the partial amendment leaves her two untouched holding rows from the original Form 4 visible on separate lines (**4,000 shares** in `Cedar Family Trust`, labelled *not repeated in the later filing of 2026-03-24*, and **2,500 shares** of `Class B Common Stock` in `Pine Voting Trust`). Right above the table, the coverage line states the three-year filing count and flags the one filing missing details so the reader knows the insider list may be incomplete.

![Who holds it table for fictional Northwind Valve Technologies Inc. showing the coverage line ("The insider count comes from 4 SEC Form 3, 4 and 5 filings made public in the last three years (newest 2026-03-24). 1 is missing details, so the insider list may be incomplete. Filings not loaded here are not counted.") above two 13F managers and three insiders, including Mara Lindholm's updated 8,500 direct Common Stock shares alongside her untouched 4,000 Common Stock Cedar Family Trust holding (marked not repeated in the later filing of 2026-03-24) and 2,500 Class B Common Stock Pine Voting Trust holding.](images/worked-example-3-holders-coverage.png)

To regenerate these three screenshots from the local web build without a database or SEC access, run `npm run build` inside `web/` and then `node scripts/capture-worked-example.mjs`.
