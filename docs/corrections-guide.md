# Registry corrections guide

The investor registry (ADR 0013) joins filer names into one investor only from evidence. When it gets one wrong, or
will not decide on its own, a person decides, and the decision is **one line in `registry/corrections.tsv`**. The
file is reviewed like code: the `git diff` is the review, and every line carries its proof.

You do not need Rust or the database to propose a correction: find the evidence, write the line, open a pull
request. Maintainers run `oe registry-build` to apply it.

## What a correction can say

| Action | Meaning | Effect at the next `oe registry-build` |
|---|---|---|
| `link` | These two identities are the same investor. | Joined at tier R (reviewed). The older investor's id is kept; the other id becomes a redirect (`investor_redirect`), so old links still work. A `link` of a Form 144 / Item 408 identity (`f144:…`, `i408:…`) to an insider (`cik:N`) attaches that notice to the insider; it does not merge investors. |
| `split` | These two identities are **not** the same; the name must not join them. | Stops the automatic name join (and, for a 13D/G name, the name index's join; see "After a split"). Works in either order. |

A correction never says two investors are *related*. Relationships (joint filers, 13D/G group members, fund
families) come from filings and are kept apart from identity.

## Identity keys

Every name the registry has seen is an *identity* with a key:

| Key | What it is |
|---|---|
| `cik:1234567` | A person or company with that SEC number (Forms 3/4/5, 13D/G, 13F, contest filings). |
| `bioguide:X000000` | A member of Congress (Congressional Biographical Directory id). |
| `holder:<name words>` | A 13D/G reporting person that gave no SEC number, by its name words (upper case, no punctuation). |
| `f144:<company cik>:<name words>` | A seller named on Form 144 notices of one company. |
| `i408:<company cik>:<name words>` | A person named in a company's Item 408 trading-plan disclosure. |

Where to read them:

* `oe investor <name or key>` lists each identity of an investor with its tier, rule and proof.
* The **Review** page (`oe serve`, then `#/review`) shows the keys of every open question with the filing that
  shows the name, and writes the line for you to copy.
* `oe registry-sample` draws a worksheet of pairs to check (see "Checking the registry as a whole").

## The line

Tab-separated, seven columns (the header is in the file):

```
action	identity_a	identity_b	proof	reviewer	date	note
```

* **proof** (required): an SEC accession number (`0001234567-26-000123`), or an address starting with
  `https://www.sec.gov/`, `https://disclosures-clerk.house.gov/` or `https://bioguide.congress.gov/`. Say
  *where in the filing* the evidence is (the signature block, the Item 5 table, the explanatory note) in the note.
* **reviewer**: your name or GitHub handle. **date**: `YYYY-MM-DD`.
* **note** (optional): one sentence. No addresses, CUSIPs, birth dates or other personal details, and no private
  individuals: the project covers people only in public or market roles.
* Lines starting with `#` and blank lines are ignored. A line without a valid proof, reviewer or date, or with an
  unknown action, fails the build and `cargo test --workspace`.

An invented example (not a real filing):

```
link	cik:1000001	holder:EXAMPLE CAPITAL PARTNERS	0001000001-26-000001	your-handle	2026-12-04	Signature block of the 13G/A names the same SEC number
split	f144:1000002:J SMITH	cik:1000003	0001000002-26-000002	your-handle	2026-12-04	The notice's owner filer number belongs to a different insider
```

## Good evidence and bad evidence

**Enough for a `link`:**
* The same legal name and SEC number stated in one filing (for example a 13G whose cover page gives the number the
  other filings use).
* A filing that says one entity is the successor or the same person under another name.
* A Form 144 whose filer number is the insider's own SEC number (this one is applied automatically; a correction is
  for the cases it cannot decide).

**Not enough (never link on these):**
* Similar names, shared surnames, relatives, the same city or employer.
* Individuals inside a 13D/G group: one group filing names several people who are not one investor.
* A guess about "who this probably is". If you cannot point to a filing, do not write the line; say so in an issue.

When unsure, a `split` is safer than a `link`: a wrong join puts one person's trades on another person's page, a
missing join only leaves two pages.

## Workflow

1. Find the question: the Review page, a profile that looks wrong, or a pair from `oe registry-sample`.
2. Open the proof filing on sec.gov and read it yourself.
3. Add the line at the end of `registry/corrections.tsv`.
4. Check the file: `cargo test --workspace` (or at least `cargo test -p oe-store`) reads it and stops on a bad line.
5. Apply it (needs the database): `oe registry-build`. Then `oe events-build` so the event feed's investor ids
   follow the new links.
6. Open a pull request with the line (and nothing else). Say in the description what you checked.

### After a split

A `split` of a 13D/G name (`holder:…`) also has to reach the name index that `oe lookup` uses: run
`oe people-index` first, then `oe registry-build`.

### Did it apply?

`oe registry-build` records every line in `registry_correction` with its outcome, shown under *Past decisions* on
the Review page:

| Outcome | Meaning |
|---|---|
| `applied` | The line did what it says. |
| `identity not in registry` | One of the keys is not (or no longer) an identity: a typo, or the name left the data. Not applied, not an error. |
| `not linked` | A `link` after which the two identities are still not one investor. Check the keys and that no `split` line contradicts it. |
| `still joined` | A `split` after which the two identities are still one investor (another reviewed `link`, directly or through a third identity, joins them). Remove or change one of the two lines. |

A `split` of two identities that were never joined is recorded as `applied` (it keeps them apart in the future).

## Undoing a correction

Delete the line (or replace it with the opposite one) and run `oe registry-build` again. The registry is derived
from the evidence and this file, so removing a line restores what the rules decide. Keep the history: the old line
stays in `git log`, which is the record of who decided what.

## Checking the registry as a whole

`oe registry-sample` draws a deterministic, stratified worksheet of pairs under `data/review/` (git-ignored). A
reviewer opens the filings, marks each pair `same`, `different` or `unsure`, and adds the verdicts to
`registry/gold.tsv` (same note rules as above). `oe registry-score [--strict]` then reports, per rule and tier, how
many automatic links the gold sample confirms. Gate 2 asks for no wrong automatic (tier A or B) link in the sample;
`--strict` exits non-zero if there is one. A wrong automatic link found this way becomes a `split` line and, if the
rule itself is at fault, a new version of the rule (`registry.holder_name@2`), never a silent change.

## Rules of the file

* One decision per line, one proof per line. No bulk lines.
* Reviewed by a second person before merge when the change joins two investors that both have trades (a wrong
  `link` is more harmful than a missing one).
* The file stays small on purpose: it is for the cases the rules cannot decide. A pattern that shows up many times
  is a reason to change a rule, not to add hundreds of lines.
