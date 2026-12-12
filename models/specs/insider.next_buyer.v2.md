# Model `insider.next_buyer@2`

**Track:** 1 (Event-to-event, 100% pure SEC filings) · **Method:** `model_method@3` (`models/method.v3.md`) · **Status:** Pre-registered · **Written:** 2026-12-12, before any artifact freeze or forward lockbox run of this version

## What changed from `@1`

1. **100% pure SEC filings — Stooq `size_band_ord` removed.** `@1` (`models/specs/insider.next_buyer.v1.md`) joined local Stooq `price_daily` for `size_band_ord`, creating a 67.7% → 38.8% missingness survivorship gradient and an ADR 0003 price dependency. `@2` reads zero price tables.
2. **Matched Purged Blocked K-Fold LightGBM (`model_method@3`).** Both baseline and full arms use `K = 4` bidirectionally purged LightGBM ensembles with isotonic calibration (`oe.tree_ensemble.v1` frozen artifact, std-only Rust scorer).
3. **Graduated `r2_filings` pure-SEC cross-filing features (+10 features, 25 total).** Selected by pre-registered Round 2 study `research.feature_headroom@1` (`research/results/feature_headroom.v1.md`, `+0.0157 [+0.0044, +0.0344]` over `r1_full`, `+0.0653` vs `base`, 6/6 walk-forward years, `ECE 0.0147`, `Cox (-0.068, 0.96)`, independently reproduced locally within `±0.0005`). Raw 13F (`r2_f13`) and XBRL (`r2_fin`) did not clear the pre-registered graduation gate and are excluded.
4. **Fresh forward single-look lockbox (`2026-11-01` through `2027-10-31`).** `@1`'s `2025-01-01..2026-10-31` lockbox was opened and retired (`models/results/insider.next_buyer.v1.md`). `@2`'s frozen artifact trains strictly on `known_on <= 2026-09-01` (enforcing the 30-day horizon + 30-day embargo gap before `2026-11-01`).

## Population & Target

Identical to `insider.next_buyer@1`:
* Non-derivative open-market Form 4 purchases (`code = 'P'`, `acquired_disposed IS DISTINCT FROM 'D'`, `transaction_date <= acc_day`, `transaction_date >= acc_day - 365`), aggregated as first reported per `(issuer_cik, canonical_buyer, transaction_date)` on `known_on`.
* Canonical buyer identity: `investor_link.investor_id` strictly with `known_on IS NOT NULL AND known_on <= case.known_on` (Tier-R leak fixed), falling back to `'cik:' || owner_cik`.
* Primary target (`k = 1`): `y = 1` iff at least one other distinct canonical insider at the same `issuer_cik` has a first-reported open-market purchase becoming public in `(known_on, known_on + 30]`. Deregistered issuers stay `y = 0`.

## Baseline arm (`base_arm`, 5 pure-SEC features)

1. `prior_90d_other_buyers`
2. `same_day_other_buyers`
3. `prior_365d_other_buyers`
4. `month_sin`
5. `month_cos`

## Full arm (`full_arm`, 25 pure-SEC features = 5 base + 10 Round 1 + 10 `r2_filings`)

Round 1 Form 4 buyer/trade features (all strictly `<= known_on` / `< known_on`):
6. `is_ceo_or_cfo`
7. `is_director`
8. `is_ten_pct`
9. `log1p_dollar_value`
10. `bounded_stake_change`
11. `filing_delay_days`
12. `routine_opportunistic`
13. `routine_regular`
14. `is_10b5_1`
15. `net_insider_flow_180d`

Round 2 `r2_filings` cross-filing & Form 4 history features (all strictly `< known_on` from append-only `issuer_filing_item`, `contest_filing`, and first-reported Form 4; verified under `up_to = None` PostgreSQL mutation-invariance test):
16. `eight_k_90d_log` — `ln(1 + 8-K filings in [known_on - 90, known_on - 1])`
17. `item_202_earnings_30d` — `1` if an 8-K Item `2.02` (earnings) became public in `[known_on - 30, known_on - 1]`
18. `item_502_leadership_180d` — `ln(1 + 8-K Item 5.02 filings in [known_on - 180, known_on - 1])`
19. `item_101_203_302_180d_log` — `ln(1 + 8-K Items 1.01/2.03/3.02 in [known_on - 180, known_on - 1])`
20. `late_notices_365d_log` — `ln(1 + NT 10-K/10-Q late notices in [known_on - 365, known_on - 1])`
21. `proxy_contest_365d` — `1` if issuer had a proxy contest filing in `[known_on - 365, known_on - 1]`
22. `issuer_unique_insiders_365d_log` — `ln(1 + distinct Form 4 filers at issuer in [known_on - 365, known_on - 1])`
23. `issuer_sells_90d_log` — `ln(1 + open-market Form 4 sale days at issuer in [known_on - 90, known_on - 1])`
24. `buyer_prior_buys_365d_log` — `ln(1 + this buyer's prior open-market buy days across all issuers in [known_on - 365, known_on - 1])`
25. `buyer_prior_sells_365d_log` — `ln(1 + this buyer's prior open-market sale days across all issuers in [known_on - 365, known_on - 1])`

## Splits, Forward Lockbox, and Pass / Kill Criteria

* **Walk-forward evidence (already established in `research.feature_headroom@1`):** 2019–2024 (6/6 positive years, matched `LL_skill = +0.0653 [+0.0214, +0.1014]`, `ECE = 0.0147`, `Cox intercept = -0.068`).
* **Frozen training cutoff:** `known_on <= 2026-09-01` (61 days before `2026-11-01`).
* **Single-look forward lockbox:** `2026-11-01` through `2027-10-31` (`k = 1`). Opened once only after `2027-11-30` (when every lockbox case's 30-day label window has closed), or on explicit maintainer command once a full calendar year of forward cases has resolved.
* **Pass:** lockbox `LL_skill >= 0.02`, two-way `(month × company)` bootstrap 95% CI lower bound `> 0`, 1/company-day weighted lockbox `LL_skill > 0`, lockbox `ECE <= 0.02`, and lockbox `|Cox intercept| <= 0.20`.
* **Kill:** lockbox `LL_skill < 0.01`, OR two-way 95% CI includes `0`, OR lockbox `ECE > 0.03`.
* **Not shown:** otherwise, or while the forward lockbox remains closed.

## Expected before running

On the fresh `2026-11-01..2027-10-31` forward lockbox, matched `LL_skill` should land near `+0.04` to `+0.07` (slightly attenuated from walk-forward `+0.065` due to walk-forward selection optimism), with `ECE <= 0.02`. Main risk: a sharp shift in aggregate insider buying frequency across 2027 could move `Cox intercept` beyond `±0.20`. Reported in full regardless of outcome.
