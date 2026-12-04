# Study `activist.new_13d_by_intent@1`

**Method:** `method@2` (`studies/method.v2.md`) · **Cluster:** company (issuer CIK) · **Written:** 2026-12-04, before the study was run · **Command:** `oe study activist.new_13d_by_intent`

## Question

After a new Schedule 13D (`activist.new_13d@1`), did the company do differently against ordinary companies of its
size and month depending on what the filer wrote under Item 4 (purpose of the transaction): plans to engage the
board or management, shares that came from a deal or a placement, an insider or controlling holder, or investment
only?

## Population

Every `activist.new_13d@1` event of the event feed (structured 13D filings exist from 2024-12-23), `known_on` up to
the price file's last day, with the Item 4 text of the event's first receipt (`schedule13_filing.purpose_of_transaction`).

## Groups

The Item 4 text, matched case-insensitively (PostgreSQL `~*`), first rule that matches wins:

| Group | Rule |
| --- | --- |
| `engagement` | `nominat\w*.{0,80}(director\|board\|candidate)`, `cooperation agreement`, `settlement agreement`, `special (general )?meeting`, `proxy (contest\|fight\|solicitation)`, `solicit\w* (of )?proxies`, `(delivered\|sent\|submitted) (a\|an open) letter`, `letter to the (board\|issuer\|company)`, `dissatisfied`, `disappointed`, `board representation`, `replace\w* .{0,40}(directors\|board\|management\|chief executive)`, `encourag\w* the (issuer\|company\|board)` |
| `deal_or_placement` | `business combination`, `merger agreement`, `plan of merger`, `in connection with the (closing\|consummation\|merger\|acquisition\|spin-?off\|reorganization\|initial public offering\|ipo\|offering\|private placement)`, `tender offer`, `founder shares`, `sponsor`, `private placement`, `subscription agreement`, `(securities\|share\|stock) purchase agreement`, `exchange agreement`, `as consideration` |
| `insider_or_controller` | `in (his\|her) capacity as`, `serves? as (a \|the )?(member of the board\|director\|officer\|chief\|chairman\|president\|ceo)`, `(director\|officer\|chairman\|chief executive officer\|founder) of the (issuer\|company)`, `employment agreement`, `equity awards?`, `compensat`, `exercise control`, `controlling (shareholder\|stockholder)`, `majority (shareholder\|stockholder)`, `pre-ipo` |
| `no_text` | no Item 4 text, or under 10 characters |
| `investment_only` | everything else (mostly "acquired for investment purposes" with the standard reservation of rights) |

The rules were tried on the Item 4 texts alone (no prices, no outcomes) before this spec was written: of 40 random
events read by hand (first 900 characters), about 30 were clearly in the right group, 4 in a wrong one (an option
award and an asset purchase not read as insider/deal, two mild engagement statements left in `investment_only`; the `encourag…` rule was
added after that read and catches one of them) and 6 could not be judged from the excerpt. Standard "may engage in discussions with management" language is common in
investment-only filings and is deliberately not an engagement rule. Counts of all 2,064 events: `investment_only`
872, `deal_or_placement` 665, `insider_or_controller` 306, `engagement` 216, `no_text` 5 (about half are old
enough for 12 months).

## Contrasts

1. `engagement` − `investment_only` (median matched excess at 252 days)

k = 5 groups + 1 contrast = 6.

## Expected before running

`engagement` above `investment_only`: studies of hedge-fund activism find gains for targets of activists that
make demands, and our entry (the first close after the filing day) misses only the filing-day jump.
`deal_or_placement` is expected lowest (many are SPAC sponsors and small placements, which have done badly as a
group). Reported whatever the result.

## Exclusions and caveats

* About 11 months of entries are old enough for 12 months (structured 13Ds start 2024-12-23), so ranges will be wide.
* The groups come from a word rule, not from reading each filing; misfiled cases push groups toward each other.
* Filers that file late or amend Item 4 later are read as first filed.
