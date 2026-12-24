//! Evidence studies (roadmap Phase 4): the common method is
//! `studies/method.v1.md` (`method@2` adds a cluster guard,
//! `studies/method.v2.md`), each study's question, groups and contrasts are in
//! `studies/specs/<name>.v<N>.md`. The specs are compiled in, so a run records
//! the SHA-256 of the exact text it followed.
//!
//! A study reads only the ledger, the event feed and `outcome` (built by
//! [`crate::build_outcomes`]); the statistics below are pure so they can be
//! tested without a database.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

use postgres::Client;

use crate::db::{check_schema, StoreError};
use crate::prices::BENCHMARK;
use crate::profile::sic_division;
use crate::rows::copy_field;

/// The common method of every study in this file.
pub const METHOD: &str = "method@1";
/// Its text (`studies/method.v1.md`).
pub const METHOD_SPEC: &str = include_str!("../../../studies/method.v1.md");
/// `method@2`: `method@1` plus a two-way (month × cluster) bootstrap and a
/// concentration rule.
pub const METHOD_V2: &str = "method@2";
/// Its text (`studies/method.v2.md`).
pub const METHOD_V2_SPEC: &str = include_str!("../../../studies/method.v2.md");
/// `method@3`: `method@2` plus split-recovered `ok_adjusted` series,
/// unadjusted `M̂(t)` size bands, SPY-calendar horizons, split `no_series` and
/// delisting reporting, as-first-reported filings, point-in-time `companyfacts`
/// share counts, cumulative cluster milestones, and `"survivors only"` labelling.
pub const METHOD_V3: &str = "method@3";
/// Its text (`studies/method.v3.md`).
pub const METHOD_V3_SPEC: &str = include_str!("../../../studies/method.v3.md");
/// `method@4`: `method@3` plus a survivorship sensitivity at 252 days (delisted cases with no
/// price get an assumed return of -100%, -30% and 0%; a scenario never creates a finding).
pub const METHOD_V4: &str = "method@4";
/// Its text (`studies/method.v4.md`).
pub const METHOD_V4_SPEC: &str = include_str!("../../../studies/method.v4.md");
/// method@4: the assumed whole-horizon return of a delisted case with no price, per scenario.
pub const SCENARIOS: &[(&str, f64)] = &[("-100%", -1.0), ("-30%", -0.30), ("0%", 0.0)];
/// method@2: ranges need this many distinct clusters among the measured cases.
pub const MIN_CLUSTERS: usize = 10;
/// method@2: no finding when one cluster holds more of a group's measured cases.
pub const MAX_CLUSTER_SHARE: f64 = 0.20;
/// Bootstrap draws per figure (method@1).
pub const DRAWS: usize = 2000;
/// Groups with fewer measured cases get no ranges (method@1).
pub const MIN_FOR_RANGES: usize = 30;

/// One study: its spec and the population query.
#[derive(Debug)]
pub struct StudyDef {
    /// `insider.buy_by_role`
    pub name: &'static str,
    pub version: u32,
    pub method: &'static str,
    /// The spec's text.
    pub spec: &'static str,
    /// Declared groups, in report order.
    pub groups: &'static [&'static str],
    /// Declared contrasts (a − b, median matched excess at 252 days).
    pub contrasts: &'static [(&'static str, &'static str)],
    /// method@2: what a cluster is (`company` = the issuer, or `member` /
    /// `manager` = the population's `cluster` column); `None` for method@1
    /// studies (month bootstrap only, concentration only reported).
    pub cluster: Option<&'static str>,
    /// Returns `kind, ref, grp, issuer_cik, known_on, receipt` and, for
    /// method@2 studies, `cluster` (`$1` = the price file's last day);
    /// `kind, ref` are the keys of `outcome`.
    population: &'static str,
}

impl StudyDef {
    /// `insider.buy_by_role@1`
    pub fn id(&self) -> String {
        format!("{}@{}", self.name, self.version)
    }

    /// k: groups + contrasts (the Bonferroni divisor of method@1).
    pub fn comparisons(&self) -> usize {
        self.groups.len() + self.contrasts.len()
    }

    /// SHA-256 of the spec with line endings normalised (a Windows checkout
    /// must give the same hash).
    pub fn spec_sha256(&self) -> String {
        oe_core::sha256_hex(self.spec.replace('\r', "").as_bytes())
    }

    /// The seed of the bootstrap: FNV-1a of the study id.
    pub fn seed(&self) -> u64 {
        fnv1a(&self.id())
    }

    /// Two-way bootstrap and the concentration rule (method@2).
    pub fn two_way(&self) -> bool {
        self.cluster.is_some()
    }

    /// The method's text.
    pub fn method_spec(&self) -> &'static str {
        if self.method == METHOD_V4 {
            METHOD_V4_SPEC
        } else if self.method == METHOD_V3 {
            METHOD_V3_SPEC
        } else if self.method == METHOD_V2 {
            METHOD_V2_SPEC
        } else {
            METHOD_SPEC
        }
    }
}

macro_rules! insider_buys {
    () => {
        "WITH buys AS (
    SELECT t.issuer_cik, t.owner_cik, t.transaction_date,
           min((f.accepted_at AT TIME ZONE 'America/New_York')::date) AS known_on,
           (array_agg(t.accession ORDER BY f.accepted_at, t.accession))[1] AS first_acc,
           sum(t.shares * t.price_per_share) FILTER (WHERE t.price_per_share > 0
               AND t.price_per_share <= 2000000 AND t.shares * t.price_per_share <= 2000000000)::float8 AS value
    FROM insider_transaction t
    JOIN filing f ON f.accession = t.accession
    WHERE NOT t.is_derivative AND t.code = 'P' AND t.acquired_disposed IS DISTINCT FROM 'D'
      AND t.transaction_date <= (f.accepted_at AT TIME ZONE 'America/New_York')::date
      AND t.transaction_date >= (f.accepted_at AT TIME ZONE 'America/New_York')::date - 365
      AND NOT EXISTS (SELECT 1 FROM insider_transaction n WHERE n.supersedes_id = t.id)
    GROUP BY t.issuer_cik, t.owner_cik, t.transaction_date
)
"
    };
}

const BUY_BY_ROLE: &str = concat!(
    insider_buys!(),
    "SELECT 'buy'::text AS kind,
       b.issuer_cik || '|' || b.owner_cik || '|' || b.transaction_date || '|P' AS ref,
       CASE WHEN r.officer_title ~* '(CHIEF EXECUTIVE|(^|[^A-Z])CEO([^A-Z]|$))' THEN 'ceo'
            WHEN r.officer_title ~* '(CHIEF FINANCIAL|(^|[^A-Z])CFO([^A-Z]|$))' THEN 'cfo'
            WHEN r.is_officer THEN 'other_officer'
            WHEN r.is_director THEN 'director'
            WHEN r.is_ten_percent_owner THEN 'ten_percent_owner'
            ELSE 'other' END AS grp,
       b.issuer_cik, b.known_on, b.first_acc AS receipt
FROM buys b
LEFT JOIN LATERAL (
    SELECT * FROM filing_owner_role r
    WHERE r.accession = b.first_acc AND r.owner_cik = b.owner_cik
    ORDER BY r.position LIMIT 1
) r ON true
WHERE b.known_on >= DATE '2015-01-01' AND b.known_on <= $1"
);

const BUY_BY_SIZE: &str = concat!(
    insider_buys!(),
    "SELECT 'buy'::text AS kind,
       b.issuer_cik || '|' || b.owner_cik || '|' || b.transaction_date || '|P' AS ref,
       CASE WHEN b.value IS NULL THEN 'unknown'
            WHEN b.value < 25000 THEN 'under_25k'
            WHEN b.value < 100000 THEN '25k_100k'
            WHEN b.value < 1000000 THEN '100k_1m'
            ELSE '1m_plus' END AS grp,
       b.issuer_cik, b.known_on, b.first_acc AS receipt
FROM buys b
WHERE b.known_on >= DATE '2015-01-01' AND b.known_on <= $1"
);

macro_rules! insider_buys_v3 {
    () => {
        "WITH raw_buys AS (
    SELECT t.issuer_cik, t.owner_cik, t.transaction_date,
           t.accession, f.accepted_at,
           (f.accepted_at AT TIME ZONE 'America/New_York')::date AS acc_day,
           min((f.accepted_at AT TIME ZONE 'America/New_York')::date)
             OVER (PARTITION BY t.issuer_cik, t.owner_cik, t.transaction_date) AS first_day,
           t.shares, t.price_per_share
    FROM insider_transaction t
    JOIN filing f ON f.accession = t.accession
    WHERE NOT t.is_derivative AND t.code = 'P' AND t.acquired_disposed IS DISTINCT FROM 'D'
      AND t.transaction_date <= (f.accepted_at AT TIME ZONE 'America/New_York')::date
      AND t.transaction_date >= (f.accepted_at AT TIME ZONE 'America/New_York')::date - 365
),
buys AS (
    -- As first reported (#12): known_on from all rows including superseded ones;
    -- dollar value summed only over rows accepted on that first day.
    SELECT issuer_cik, owner_cik, transaction_date,
           first_day AS known_on,
           (array_agg(accession ORDER BY accepted_at, accession))[1] AS first_acc,
           sum(shares * price_per_share) FILTER (WHERE acc_day = first_day
               AND price_per_share > 0 AND price_per_share <= 2000000
               AND shares * price_per_share <= 2000000000)::float8 AS value
    FROM raw_buys
    GROUP BY issuer_cik, owner_cik, transaction_date, first_day
)
"
    };
}

const BUY_BY_ROLE_V3: &str = concat!(
    insider_buys_v3!(),
    "SELECT 'buy'::text AS kind,
       b.issuer_cik || '|' || b.owner_cik || '|' || b.transaction_date || '|P' AS ref,
       CASE WHEN r.officer_title ~* '(CHIEF EXECUTIVE|(^|[^A-Z])CEO([^A-Z]|$))' THEN 'ceo'
            WHEN r.officer_title ~* '(CHIEF FINANCIAL|(^|[^A-Z])CFO([^A-Z]|$))' THEN 'cfo'
            WHEN r.is_officer THEN 'other_officer'
            WHEN r.is_director THEN 'director'
            WHEN r.is_ten_percent_owner THEN 'ten_percent_owner'
            ELSE 'other' END AS grp,
       b.issuer_cik, b.known_on, b.first_acc AS receipt
FROM buys b
LEFT JOIN LATERAL (
    SELECT * FROM filing_owner_role r
    WHERE r.accession = b.first_acc AND r.owner_cik = b.owner_cik
    ORDER BY r.position LIMIT 1
) r ON true
WHERE b.known_on >= DATE '2015-01-01' AND b.known_on <= $1"
);

const BUY_BY_SIZE_V3: &str = concat!(
    insider_buys_v3!(),
    "SELECT 'buy'::text AS kind,
       b.issuer_cik || '|' || b.owner_cik || '|' || b.transaction_date || '|P' AS ref,
       CASE WHEN b.value IS NULL THEN 'unknown'
            WHEN b.value < 25000 THEN 'under_25k'
            WHEN b.value < 100000 THEN '25k_100k'
            WHEN b.value < 1000000 THEN '100k_1m'
            ELSE '1m_plus' END AS grp,
       b.issuer_cik, b.known_on, b.first_acc AS receipt
FROM buys b
WHERE b.known_on >= DATE '2015-01-01' AND b.known_on <= $1"
);

/// Cumulative cluster-buy milestones (`ge_3`, `ge_4`, `ge_5`, `ge_10`), each
/// dated on the exact day the k-th distinct buyer's filing became public
/// (`buyers_by_day` in the event body, with `known_on` fallback for `ge_3`).
const CLUSTER_BY_BUYERS_V3: &str = "
WITH thresholds(grp, k) AS (
    VALUES ('ge_3', 3), ('ge_4', 4), ('ge_5', 5), ('ge_10', 10)
),
milestones AS (
    SELECT e.alert_key, e.issuer_cik, e.known_on AS base_known_on,
           e.body::jsonb -> 'receipts' -> 0 ->> 'accession' AS receipt,
           t.grp, t.k,
           CASE
               WHEN jsonb_typeof(e.body::jsonb -> 'buyers_by_day') = 'array' THEN
                   (SELECT min((elem ->> 0)::date)
                    FROM jsonb_array_elements(e.body::jsonb -> 'buyers_by_day') elem
                    WHERE (elem ->> 1)::int >= t.k)
               WHEN t.k = 3 THEN e.known_on
               ELSE NULL
           END AS milestone_day
    FROM event_feed e
    CROSS JOIN thresholds t
    WHERE e.rule_id = 'insider.cluster_buy@1'
      AND e.known_on >= DATE '2015-01-01' AND e.known_on <= $1
)
SELECT 'event'::text AS kind,
       CASE WHEN grp = 'ge_3' THEN alert_key ELSE alert_key || '|' || grp END AS ref,
       grp, issuer_cik, milestone_day AS known_on, receipt
FROM milestones
WHERE milestone_day IS NOT NULL AND milestone_day <= $1";

const CLUSTER_BY_BUYERS: &str = "
SELECT 'event'::text AS kind, e.alert_key AS ref,
       CASE WHEN c.n = 3 THEN '3' WHEN c.n = 4 THEN '4'
            WHEN c.n BETWEEN 5 AND 9 THEN '5_to_9' ELSE '10_plus' END AS grp,
       e.issuer_cik, e.known_on, e.body::jsonb -> 'receipts' -> 0 ->> 'accession' AS receipt
FROM event_feed e
CROSS JOIN LATERAL (SELECT jsonb_array_length(e.body::jsonb -> 'people') AS n) c
WHERE e.rule_id = 'insider.cluster_buy@1' AND c.n >= 3
  AND e.known_on >= DATE '2015-01-01' AND e.known_on <= $1";

const PLANNED_FIRST_VS_ROUTINE: &str = "
SELECT 'event'::text AS kind, e.alert_key AS ref,
       CASE WHEN e.headline LIKE '%(first in a year)' THEN 'first_in_year'
            WHEN e.headline LIKE '%(routine seller)' THEN 'routine'
            ELSE 'some_history' END AS grp,
       e.issuer_cik, e.known_on, e.body::jsonb -> 'receipts' -> 0 ->> 'accession' AS receipt
FROM event_feed e
WHERE e.rule_id = 'insider.planned_sale@2'
  AND e.known_on >= DATE '2024-04-01' AND e.known_on <= $1";

const PLAN_ENDED_COOLING_OFF: &str = "
SELECT 'event'::text AS kind, e.alert_key AS ref,
       CASE WHEN EXISTS (SELECT 1 FROM jsonb_array_elements_text(e.body::jsonb -> 'details') d
                         WHERE d LIKE 'The plan was adopted %within the 90-day cooling-off%')
                 THEN 'within_cooling_off'
            WHEN EXISTS (SELECT 1 FROM jsonb_array_elements_text(e.body::jsonb -> 'details') d
                         WHERE d LIKE 'The plan was adopted %: it lasted %')
                 THEN 'after_cooling_off'
            ELSE 'adoption_unknown' END AS grp,
       e.issuer_cik, e.known_on, e.body::jsonb -> 'receipts' -> 0 ->> 'accession' AS receipt
FROM event_feed e
WHERE e.rule_id = 'insider.plan_terminated@2' AND e.known_on <= $1";

pub(crate) const NEW_13D_BY_INTENT: &str = "
SELECT 'event'::text AS kind, e.alert_key AS ref,
       CASE WHEN s.purpose_of_transaction ~* '(nominat\\w*.{0,80}(director|board|candidate)|cooperation agreement|settlement agreement|special (general )?meeting|proxy (contest|fight|solicitation)|solicit\\w* (of )?proxies|(delivered|sent|submitted) (a|an open) letter|letter to the (board|issuer|company)|dissatisfied|disappointed|board representation|replace\\w* .{0,40}(directors|board|management|chief executive)|encourag\\w* the (issuer|company|board))'
                 THEN 'engagement'
            WHEN s.purpose_of_transaction ~* '(business combination|merger agreement|plan of merger|in connection with the (closing|consummation|merger|acquisition|spin-?off|reorganization|initial public offering|ipo|offering|private placement)|tender offer|founder shares|sponsor|private placement|subscription agreement|securities purchase agreement|share purchase agreement|stock purchase agreement|exchange agreement|as consideration)'
                 THEN 'deal_or_placement'
            WHEN s.purpose_of_transaction ~* '(in (his|her) capacity as|serves? as (a |the )?(member of the board|director|officer|chief|chairman|president|ceo)|(director|officer|chairman|chief executive officer|founder) of the (issuer|company)|employment agreement|equity awards?|compensat|exercise control|controlling (shareholder|stockholder)|majority (shareholder|stockholder)|pre-ipo)'
                 THEN 'insider_or_controller'
            WHEN s.purpose_of_transaction IS NULL OR length(trim(s.purpose_of_transaction)) < 10
                 THEN 'no_text'
            ELSE 'investment_only' END AS grp,
       e.issuer_cik, e.known_on, e.body::jsonb -> 'receipts' -> 0 ->> 'accession' AS receipt,
       e.issuer_cik::text AS cluster
FROM event_feed e
LEFT JOIN schedule13_filing s ON s.accession = e.body::jsonb -> 'receipts' -> 0 ->> 'accession'
WHERE e.rule_id = 'activist.new_13d@1' AND e.known_on <= $1";

const TRADE_BY_COMMITTEE: &str = "
WITH map (committee, lo, hi) AS (VALUES
    ('HSAG', 100, 999), ('HSAG', 2000, 2099), ('HSAG', 2870, 2879), ('HSAG', 3523, 3523), ('HSAG', 5150, 5159),
    ('HSAS', 3480, 3489), ('HSAS', 3720, 3732), ('HSAS', 3760, 3769), ('HSAS', 3795, 3795), ('HSAS', 3812, 3812),
    ('HSBA', 6000, 6799),
    ('HSIF', 1300, 1399), ('HSIF', 2830, 2836), ('HSIF', 2900, 2999), ('HSIF', 3710, 3716), ('HSIF', 3841, 3845),
    ('HSIF', 3851, 3851), ('HSIF', 4800, 4999), ('HSIF', 7370, 7379), ('HSIF', 8000, 8099),
    ('HSII', 800, 899), ('HSII', 1000, 1499),
    ('HSPW', 1600, 1699), ('HSPW', 3743, 3743), ('HSPW', 4000, 4799),
    ('HSSY', 3760, 3769), ('HSSY', 8731, 8731),
    ('HSWM', 6324, 6324), ('HSWM', 8000, 8099),
    ('HSHM', 7381, 7382),
    ('HSED', 8200, 8299)
),
mem AS (
    SELECT DISTINCT m.bioguide_id, coalesce(c.parent_id, c.committee_id) AS committee
    FROM committee_membership m JOIN committee c USING (committee_id)
    WHERE m.taken_on = (SELECT max(taken_on) FROM committee_membership)
),
t AS (
    SELECT CASE WHEN h.tx_type = 'P' THEN 'official_buy' ELSE 'official_sale' END AS kind,
           h.doc_id || '|' || h.line_no AS ref, h.issuer_cik, r.filed_on AS known_on, l.bioguide_id,
           CASE WHEN h.tx_type = 'P' THEN 'buy' ELSE 'sale' END AS side, h.doc_id
    FROM house_transaction h
    JOIN house_report r USING (doc_id)
    JOIN house_report_link l USING (doc_id)
    WHERE h.issuer_cik IS NOT NULL AND h.tx_type IN ('P', 'S', 'S (partial)')
      AND l.bioguide_id IS NOT NULL
      AND r.filed_on >= DATE '2025-02-01' AND r.filed_on <= $1
)
SELECT t.kind, t.ref,
       t.side || '_' || CASE
           WHEN NOT EXISTS (SELECT 1 FROM mem WHERE mem.bioguide_id = t.bioguide_id)
                OR sic.sic IS NULL OR sic.sic !~ '^[0-9]{1,4}$' THEN 'unknown'
           WHEN EXISTS (SELECT 1 FROM mem JOIN map ON map.committee = mem.committee
                        WHERE mem.bioguide_id = t.bioguide_id
                          AND sic.sic::int BETWEEN map.lo AND map.hi) THEN 'oversees'
           ELSE 'other' END AS grp,
       t.issuer_cik, t.known_on, t.doc_id AS receipt, t.bioguide_id AS cluster
FROM t
LEFT JOIN issuer_sic sic ON sic.cik = t.issuer_cik";

const NEW_POSITION_BY_MANAGER: &str = "
SELECT 'event'::text AS kind, e.alert_key AS ref,
       CASE WHEN n.lines < 50 THEN 'focused' WHEN n.lines < 500 THEN 'mid' ELSE 'broad' END AS grp,
       e.issuer_cik, e.known_on, e.body::jsonb -> 'receipts' -> 0 ->> 'accession' AS receipt,
       split_part(e.alert_key, '|', 2) AS cluster
FROM event_feed e
CROSS JOIN LATERAL (
    SELECT count(*) AS lines FROM f13_holding h
    WHERE h.accession = e.body::jsonb -> 'receipts' -> 0 ->> 'accession'
      AND h.share_type = 'SH' AND h.put_call IS NULL
) n
WHERE e.rule_id = 'fund.new_position@1' AND e.known_on <= $1";

/// Every study `oe study` knows, in the order of the roadmap.
pub static STUDIES: &[StudyDef] = &[
    StudyDef {
        name: "insider.buy_by_role",
        version: 1,
        method: METHOD,
        spec: include_str!("../../../studies/specs/insider.buy_by_role.v1.md"),
        groups: &[
            "ceo",
            "cfo",
            "other_officer",
            "director",
            "ten_percent_owner",
            "other",
        ],
        contrasts: &[("ceo", "director"), ("cfo", "director")],
        cluster: None,
        population: BUY_BY_ROLE,
    },
    StudyDef {
        name: "insider.buy_by_size",
        version: 1,
        method: METHOD,
        spec: include_str!("../../../studies/specs/insider.buy_by_size.v1.md"),
        groups: &["under_25k", "25k_100k", "100k_1m", "1m_plus", "unknown"],
        contrasts: &[("1m_plus", "under_25k")],
        cluster: None,
        population: BUY_BY_SIZE,
    },
    StudyDef {
        name: "insider.cluster_buy_by_buyers",
        version: 1,
        method: METHOD,
        spec: include_str!("../../../studies/specs/insider.cluster_buy_by_buyers.v1.md"),
        groups: &["3", "4", "5_to_9", "10_plus"],
        contrasts: &[("5_to_9", "3")],
        cluster: None,
        population: CLUSTER_BY_BUYERS,
    },
    StudyDef {
        name: "insider.planned_sale_first_vs_routine",
        version: 1,
        method: METHOD,
        spec: include_str!("../../../studies/specs/insider.planned_sale_first_vs_routine.v1.md"),
        groups: &["first_in_year", "some_history", "routine"],
        contrasts: &[("first_in_year", "routine")],
        cluster: None,
        population: PLANNED_FIRST_VS_ROUTINE,
    },
    StudyDef {
        name: "insider.plan_ended_cooling_off",
        version: 1,
        method: METHOD,
        spec: include_str!("../../../studies/specs/insider.plan_ended_cooling_off.v1.md"),
        groups: &[
            "within_cooling_off",
            "after_cooling_off",
            "adoption_unknown",
        ],
        contrasts: &[("within_cooling_off", "after_cooling_off")],
        cluster: None,
        population: PLAN_ENDED_COOLING_OFF,
    },
    StudyDef {
        name: "insider.buy_by_role",
        version: 2,
        method: METHOD_V2,
        spec: include_str!("../../../studies/specs/insider.buy_by_role.v2.md"),
        groups: &[
            "ceo",
            "cfo",
            "other_officer",
            "director",
            "ten_percent_owner",
            "other",
        ],
        contrasts: &[("ceo", "director"), ("cfo", "director")],
        cluster: Some("company"),
        population: BUY_BY_ROLE,
    },
    StudyDef {
        name: "insider.buy_by_size",
        version: 2,
        method: METHOD_V2,
        spec: include_str!("../../../studies/specs/insider.buy_by_size.v2.md"),
        groups: &["under_25k", "25k_100k", "100k_1m", "1m_plus", "unknown"],
        contrasts: &[("1m_plus", "under_25k")],
        cluster: Some("company"),
        population: BUY_BY_SIZE,
    },
    StudyDef {
        name: "insider.cluster_buy_by_buyers",
        version: 2,
        method: METHOD_V2,
        spec: include_str!("../../../studies/specs/insider.cluster_buy_by_buyers.v2.md"),
        groups: &["3", "4", "5_to_9", "10_plus"],
        contrasts: &[("5_to_9", "3")],
        cluster: Some("company"),
        population: CLUSTER_BY_BUYERS,
    },
    StudyDef {
        name: "insider.planned_sale_first_vs_routine",
        version: 2,
        method: METHOD_V2,
        spec: include_str!("../../../studies/specs/insider.planned_sale_first_vs_routine.v2.md"),
        groups: &["first_in_year", "some_history", "routine"],
        contrasts: &[("first_in_year", "routine")],
        cluster: Some("company"),
        population: PLANNED_FIRST_VS_ROUTINE,
    },
    StudyDef {
        name: "insider.plan_ended_cooling_off",
        version: 2,
        method: METHOD_V2,
        spec: include_str!("../../../studies/specs/insider.plan_ended_cooling_off.v2.md"),
        groups: &[
            "within_cooling_off",
            "after_cooling_off",
            "adoption_unknown",
        ],
        contrasts: &[("within_cooling_off", "after_cooling_off")],
        cluster: Some("company"),
        population: PLAN_ENDED_COOLING_OFF,
    },
    StudyDef {
        name: "activist.new_13d_by_intent",
        version: 1,
        method: METHOD_V2,
        spec: include_str!("../../../studies/specs/activist.new_13d_by_intent.v1.md"),
        groups: &[
            "engagement",
            "deal_or_placement",
            "insider_or_controller",
            "investment_only",
            "no_text",
        ],
        contrasts: &[("engagement", "investment_only")],
        cluster: Some("company"),
        population: NEW_13D_BY_INTENT,
    },
    StudyDef {
        name: "official.trade_by_committee",
        version: 1,
        method: METHOD_V2,
        spec: include_str!("../../../studies/specs/official.trade_by_committee.v1.md"),
        groups: &[
            "buy_oversees",
            "buy_other",
            "buy_unknown",
            "sale_oversees",
            "sale_other",
            "sale_unknown",
        ],
        contrasts: &[
            ("buy_oversees", "buy_other"),
            ("sale_oversees", "sale_other"),
        ],
        cluster: Some("member"),
        population: TRADE_BY_COMMITTEE,
    },
    StudyDef {
        name: "fund.new_position_by_manager",
        version: 1,
        method: METHOD_V2,
        spec: include_str!("../../../studies/specs/fund.new_position_by_manager.v1.md"),
        groups: &["focused", "mid", "broad"],
        contrasts: &[("focused", "broad")],
        cluster: Some("manager"),
        population: NEW_POSITION_BY_MANAGER,
    },
    // method@3 studies (M̂(t) size bands, ok_adjusted, SPY-calendar horizons,
    // split no_series + delisting counts, as-first-reported, cumulative clusters).
    StudyDef {
        name: "insider.buy_by_role",
        version: 3,
        method: METHOD_V3,
        spec: include_str!("../../../studies/specs/insider.buy_by_role.v3.md"),
        groups: &[
            "ceo",
            "cfo",
            "other_officer",
            "director",
            "ten_percent_owner",
            "other",
        ],
        contrasts: &[("ceo", "director"), ("cfo", "director")],
        cluster: Some("company"),
        population: BUY_BY_ROLE_V3,
    },
    StudyDef {
        name: "insider.buy_by_size",
        version: 3,
        method: METHOD_V3,
        spec: include_str!("../../../studies/specs/insider.buy_by_size.v3.md"),
        groups: &["under_25k", "25k_100k", "100k_1m", "1m_plus", "unknown"],
        contrasts: &[("1m_plus", "under_25k")],
        cluster: Some("company"),
        population: BUY_BY_SIZE_V3,
    },
    StudyDef {
        name: "insider.cluster_buy_by_buyers",
        version: 3,
        method: METHOD_V3,
        spec: include_str!("../../../studies/specs/insider.cluster_buy_by_buyers.v3.md"),
        groups: &["ge_3", "ge_4", "ge_5", "ge_10"],
        contrasts: &[("ge_5", "ge_3")],
        cluster: Some("company"),
        population: CLUSTER_BY_BUYERS_V3,
    },
    StudyDef {
        name: "insider.planned_sale_first_vs_routine",
        version: 3,
        method: METHOD_V3,
        spec: include_str!("../../../studies/specs/insider.planned_sale_first_vs_routine.v3.md"),
        groups: &["first_in_year", "some_history", "routine"],
        contrasts: &[("first_in_year", "routine")],
        cluster: Some("company"),
        population: PLANNED_FIRST_VS_ROUTINE,
    },
    StudyDef {
        name: "insider.plan_ended_cooling_off",
        version: 3,
        method: METHOD_V3,
        spec: include_str!("../../../studies/specs/insider.plan_ended_cooling_off.v3.md"),
        groups: &[
            "within_cooling_off",
            "after_cooling_off",
            "adoption_unknown",
        ],
        contrasts: &[("within_cooling_off", "after_cooling_off")],
        cluster: Some("company"),
        population: PLAN_ENDED_COOLING_OFF,
    },
    StudyDef {
        name: "activist.new_13d_by_intent",
        version: 2,
        method: METHOD_V3,
        spec: include_str!("../../../studies/specs/activist.new_13d_by_intent.v2.md"),
        groups: &[
            "engagement",
            "deal_or_placement",
            "insider_or_controller",
            "investment_only",
            "no_text",
        ],
        contrasts: &[("engagement", "investment_only")],
        cluster: Some("company"),
        population: NEW_13D_BY_INTENT,
    },
    StudyDef {
        name: "official.trade_by_committee",
        version: 2,
        method: METHOD_V3,
        spec: include_str!("../../../studies/specs/official.trade_by_committee.v2.md"),
        groups: &[
            "buy_oversees",
            "buy_other",
            "buy_unknown",
            "sale_oversees",
            "sale_other",
            "sale_unknown",
        ],
        contrasts: &[
            ("buy_oversees", "buy_other"),
            ("sale_oversees", "sale_other"),
        ],
        cluster: Some("member"),
        population: TRADE_BY_COMMITTEE,
    },
    StudyDef {
        name: "fund.new_position_by_manager",
        version: 2,
        method: METHOD_V3,
        spec: include_str!("../../../studies/specs/fund.new_position_by_manager.v2.md"),
        groups: &["focused", "mid", "broad"],
        contrasts: &[("focused", "broad")],
        cluster: Some("manager"),
        population: NEW_POSITION_BY_MANAGER,
    },
    // method@4 studies (method@3 plus the survivorship sensitivity at 252 days).
    StudyDef {
        name: "insider.buy_by_role",
        version: 4,
        method: METHOD_V4,
        spec: include_str!("../../../studies/specs/insider.buy_by_role.v4.md"),
        groups: &[
            "ceo",
            "cfo",
            "other_officer",
            "director",
            "ten_percent_owner",
            "other",
        ],
        contrasts: &[("ceo", "director"), ("cfo", "director")],
        cluster: Some("company"),
        population: BUY_BY_ROLE_V3,
    },
    StudyDef {
        name: "insider.buy_by_size",
        version: 4,
        method: METHOD_V4,
        spec: include_str!("../../../studies/specs/insider.buy_by_size.v4.md"),
        groups: &["under_25k", "25k_100k", "100k_1m", "1m_plus", "unknown"],
        contrasts: &[("1m_plus", "under_25k")],
        cluster: Some("company"),
        population: BUY_BY_SIZE_V3,
    },
    StudyDef {
        name: "insider.cluster_buy_by_buyers",
        version: 4,
        method: METHOD_V4,
        spec: include_str!("../../../studies/specs/insider.cluster_buy_by_buyers.v4.md"),
        groups: &["ge_3", "ge_4", "ge_5", "ge_10"],
        contrasts: &[("ge_5", "ge_3")],
        cluster: Some("company"),
        population: CLUSTER_BY_BUYERS_V3,
    },
    StudyDef {
        name: "insider.planned_sale_first_vs_routine",
        version: 4,
        method: METHOD_V4,
        spec: include_str!("../../../studies/specs/insider.planned_sale_first_vs_routine.v4.md"),
        groups: &["first_in_year", "some_history", "routine"],
        contrasts: &[("first_in_year", "routine")],
        cluster: Some("company"),
        population: PLANNED_FIRST_VS_ROUTINE,
    },
    StudyDef {
        name: "insider.plan_ended_cooling_off",
        version: 4,
        method: METHOD_V4,
        spec: include_str!("../../../studies/specs/insider.plan_ended_cooling_off.v4.md"),
        groups: &[
            "within_cooling_off",
            "after_cooling_off",
            "adoption_unknown",
        ],
        contrasts: &[("within_cooling_off", "after_cooling_off")],
        cluster: Some("company"),
        population: PLAN_ENDED_COOLING_OFF,
    },
    StudyDef {
        name: "activist.new_13d_by_intent",
        version: 3,
        method: METHOD_V4,
        spec: include_str!("../../../studies/specs/activist.new_13d_by_intent.v3.md"),
        groups: &[
            "engagement",
            "deal_or_placement",
            "insider_or_controller",
            "investment_only",
            "no_text",
        ],
        contrasts: &[("engagement", "investment_only")],
        cluster: Some("company"),
        population: NEW_13D_BY_INTENT,
    },
    StudyDef {
        name: "official.trade_by_committee",
        version: 3,
        method: METHOD_V4,
        spec: include_str!("../../../studies/specs/official.trade_by_committee.v3.md"),
        groups: &[
            "buy_oversees",
            "buy_other",
            "buy_unknown",
            "sale_oversees",
            "sale_other",
            "sale_unknown",
        ],
        contrasts: &[
            ("buy_oversees", "buy_other"),
            ("sale_oversees", "sale_other"),
        ],
        cluster: Some("member"),
        population: TRADE_BY_COMMITTEE,
    },
    StudyDef {
        name: "fund.new_position_by_manager",
        version: 3,
        method: METHOD_V4,
        spec: include_str!("../../../studies/specs/fund.new_position_by_manager.v3.md"),
        groups: &["focused", "mid", "broad"],
        contrasts: &[("focused", "broad")],
        cluster: Some("manager"),
        population: NEW_POSITION_BY_MANAGER,
    },
];

/// A study by name (`insider.buy_by_role`) or id (`insider.buy_by_role@1`).
///
/// A bare name is its latest version; the older ones run by id.
pub fn find_study(name: &str) -> Option<&'static StudyDef> {
    STUDIES.iter().find(|d| d.id() == name).or_else(|| {
        STUDIES
            .iter()
            .filter(|d| d.name == name)
            .max_by_key(|d| d.version)
    })
}

// ---------------------------------------------------------------------------
// Pure part: cases, yardstick cells, figures, bootstrap.

/// What happened to a case at one horizon (method@1, "Counted, never dropped").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaseStatus {
    NoSeries,
    NoEntry,
    TooRecent,
    Ended,
    Measured,
}

impl CaseStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            CaseStatus::NoSeries => "no_series",
            CaseStatus::NoEntry => "no_entry",
            CaseStatus::TooRecent => "too_recent",
            CaseStatus::Ended => "ended",
            CaseStatus::Measured => "measured",
        }
    }
}

/// One case as the study reads it.
#[derive(Debug, Clone, Default)]
pub struct CaseInput {
    pub group: String,
    /// The company has a checked price series.
    pub has_series: bool,
    /// An entry close was found within 10 days.
    pub entry: bool,
    /// Entry at least 365 days before the price file's end.
    pub old252: bool,
    /// Entry at least 92 days before the price file's end.
    pub old63: bool,
    /// Entry month, `YYYY-MM`.
    pub month: Option<String>,
    /// Size band at entry (`micro`, `small`, `mid`, `large`, `unknown`).
    pub band: Option<String>,
    pub sic: Option<String>,
    /// method@2 cluster key (company, member, manager); `None` = its own.
    pub cluster: Option<String>,
    pub r252: Option<f64>,
    pub x252: Option<f64>,
    pub r63: Option<f64>,
    pub x63: Option<f64>,
    /// method@3: reason when `has_series == false` (`not_in_file`, `series_mismatch`,
    /// `series_unchecked`, `no_ticker`).
    pub no_series_reason: Option<String>,
    /// method@3: issuer filed Form 25/15 or 8-K 3.01/1.03 within 365 days after `known_on`.
    pub delisted_252: bool,
    /// method@4: month of the first SPY close after `known_on` (`YYYY-MM`).
    pub spy_month: Option<String>,
    /// method@4: SPY's return from that close to 252 SPY trading days later; `None` while too recent.
    pub spy_r252: Option<f64>,
}

impl CaseInput {
    pub fn status(&self, horizon: u32) -> CaseStatus {
        let (old, r) = if horizon == 63 {
            (self.old63, self.r63)
        } else {
            (self.old252, self.r252)
        };
        if !self.has_series {
            CaseStatus::NoSeries
        } else if !self.entry {
            CaseStatus::NoEntry
        } else if !old {
            CaseStatus::TooRecent
        } else if r.is_none() {
            CaseStatus::Ended
        } else {
            CaseStatus::Measured
        }
    }

    fn x(&self, horizon: u32) -> Option<f64> {
        if horizon == 63 {
            self.x63
        } else {
            self.x252
        }
    }

    fn r(&self, horizon: u32) -> Option<f64> {
        if horizon == 63 {
            self.r63
        } else {
            self.r252
        }
    }
}

/// One `baseline.any_month` row.
#[derive(Debug, Clone)]
pub struct BaselineRow {
    pub month: String,
    pub band: String,
    pub sic: Option<String>,
    pub x252: Option<f64>,
    pub x63: Option<f64>,
}

/// Median `x` of the baseline rows per cell, at 252 and 63 days.
#[derive(Debug, Default)]
pub struct Yardstick {
    by_band: HashMap<(String, String), [Option<f64>; 2]>,
    by_month: HashMap<String, [Option<f64>; 2]>,
    by_division: HashMap<(String, &'static str), [Option<f64>; 2]>,
}

fn slot(horizon: u32) -> usize {
    usize::from(horizon == 63)
}

impl Yardstick {
    pub fn from_rows(rows: &[BaselineRow]) -> Yardstick {
        type Acc = [Vec<f64>; 2];
        let mut band: HashMap<(String, String), Acc> = HashMap::new();
        let mut month: HashMap<String, Acc> = HashMap::new();
        let mut div: HashMap<(String, &'static str), Acc> = HashMap::new();
        for r in rows {
            let d = r.sic.as_deref().map(|s| sic_division(s).0);
            for (i, v) in [r.x252, r.x63].into_iter().enumerate() {
                let Some(v) = v.filter(|v| v.is_finite()) else {
                    continue;
                };
                if r.band != "unknown" {
                    band.entry((r.month.clone(), r.band.clone())).or_default()[i].push(v);
                }
                month.entry(r.month.clone()).or_default()[i].push(v);
                if let Some(d) = d.filter(|d| *d != "?") {
                    div.entry((r.month.clone(), d)).or_default()[i].push(v);
                }
            }
        }
        fn fold<K: std::hash::Hash + Eq>(m: HashMap<K, Acc>) -> HashMap<K, [Option<f64>; 2]> {
            m.into_iter()
                .map(|(k, [mut a, mut b])| (k, [median(&mut a), median(&mut b)]))
                .collect()
        }
        Yardstick {
            by_band: fold(band),
            by_month: fold(month),
            by_division: fold(div),
        }
    }

    /// The case's cell value: entry month × size band, or the month over all
    /// rows when the band is unknown (or the cell is empty).
    pub fn matched(&self, month: &str, band: Option<&str>, horizon: u32) -> Option<f64> {
        let s = slot(horizon);
        band.filter(|b| *b != "unknown")
            .and_then(|b| self.by_band.get(&(month.to_string(), b.to_string())))
            .and_then(|v| v[s])
            .or_else(|| self.by_month.get(month).and_then(|v| v[s]))
    }

    /// Entry month × SIC division; `None` without a usable code.
    pub fn sector(&self, month: &str, sic: Option<&str>, horizon: u32) -> Option<f64> {
        let d = sic_division(sic?).0;
        if d == "?" {
            return None;
        }
        self.by_division
            .get(&(month.to_string(), d))
            .and_then(|v| v[slot(horizon)])
    }
}

/// Median of the finite values (sorts in place); `None` when empty.
pub fn median(v: &mut [f64]) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_unstable_by(f64::total_cmp);
    let n = v.len();
    Some(if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    })
}

fn share_above_zero(v: &[f64]) -> Option<f64> {
    if v.is_empty() {
        None
    } else {
        Some(v.iter().filter(|x| **x > 0.0).count() as f64 / v.len() as f64)
    }
}

/// Counts of method@1/2/3's survivorship list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub population: u64,
    pub no_series: u64,
    pub not_in_file: u64,
    pub series_mismatch: u64,
    pub series_unchecked: u64,
    pub no_ticker: u64,
    pub no_entry: u64,
    pub too_recent: u64,
    pub ended: u64,
    pub delisted: u64,
    pub measured: u64,
    /// Measured, but no yardstick cell for the month (should be 0).
    pub no_cell: u64,
}

/// A bootstrap range: the plain 95% one and the adjusted one (1 − 0.05/k).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Range {
    pub lo: f64,
    pub hi: f64,
    pub adj_lo: f64,
    pub adj_hi: f64,
}

impl Range {
    /// The adjusted range is wholly above or below zero (a finding, method@1).
    pub fn adjusted_excludes_zero(&self) -> bool {
        self.adj_lo > 0.0 || self.adj_hi < 0.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FigureKind {
    Group,
    Contrast,
}

/// One line of a study's result.
#[derive(Debug, Clone, PartialEq)]
pub struct Figure {
    /// method@4: `None` for the base figure, else the sensitivity scenario (`-100%`, `-30%`, `0%`).
    pub scenario: Option<String>,
    pub kind: FigureKind,
    /// Group name, or `a - b`.
    pub grp: String,
    pub horizon: u32,
    pub counts: Counts,
    /// Median matched excess (for a contrast: the difference of the medians).
    pub median_m: Option<f64>,
    pub m_range: Option<Range>,
    pub share_beat: Option<f64>,
    pub share_range: Option<Range>,
    pub median_x: Option<f64>,
    pub median_r: Option<f64>,
    pub median_sector_m: Option<f64>,
    pub sector_n: u64,
    /// Of the cases that ended: median 63-day return, where it exists.
    pub ended_median_r63: Option<f64>,
    pub ended_r63_n: u64,
    /// Distinct clusters among the cases with a matched excess (for a
    /// contrast: the smaller of its two groups).
    pub clusters: u64,
    /// The largest cluster's share of those cases (for a contrast: the larger
    /// of its two groups).
    pub top_cluster_share: Option<f64>,
}

impl Figure {
    /// A finding: the adjusted range leaves out zero and, under method@2,
    /// no cluster holds more than 20% of the cases.
    pub fn is_finding(&self, two_way: bool) -> bool {
        self.m_range.is_some_and(|r| r.adjusted_excludes_zero())
            && (!two_way
                || self
                    .top_cluster_share
                    .is_some_and(|t| t <= MAX_CLUSTER_SHARE))
    }

    /// method@2: the adjusted range leaves out zero but one cluster holds
    /// more than 20% of the cases.
    pub fn is_concentrated(&self, two_way: bool) -> bool {
        two_way
            && self.m_range.is_some_and(|r| r.adjusted_excludes_zero())
            && !self.is_finding(two_way)
    }
}

/// SplitMix64: small, seeded, the same everywhere.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `0..n` (n < 2^32).
    fn below(&mut self, n: usize) -> usize {
        (((self.next() >> 32) * n as u64) >> 32) as usize
    }
}

fn fnv1a(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Percentile by nearest rank on sorted draws.
fn quantile(sorted: &[f64], q: f64) -> f64 {
    let i = (q * (sorted.len() - 1) as f64).round() as usize;
    sorted[i.min(sorted.len() - 1)]
}

fn range_of(mut draws: Vec<f64>, k: usize) -> Option<Range> {
    draws.retain(|v| v.is_finite());
    if draws.len() < 100 {
        return None;
    }
    draws.sort_unstable_by(f64::total_cmp);
    let a = 0.05;
    let adj = a / k.max(1) as f64;
    Some(Range {
        lo: quantile(&draws, a / 2.0),
        hi: quantile(&draws, 1.0 - a / 2.0),
        adj_lo: quantile(&draws, adj / 2.0),
        adj_hi: quantile(&draws, 1.0 - adj / 2.0),
    })
}

/// Weighted median of values sorted ascending (`w` parallel); with every
/// weight 1 it is the plain median. `None` when the weights sum to zero.
fn weighted_median(sorted: &[f64], w: &[u32]) -> Option<f64> {
    let total: u64 = w.iter().map(|&w| u64::from(w)).sum();
    if total == 0 {
        return None;
    }
    let mut cum: u64 = 0;
    for (i, &wi) in w.iter().enumerate() {
        if wi == 0 {
            continue;
        }
        cum += u64::from(wi);
        if cum * 2 > total {
            return Some(sorted[i]);
        }
        if cum * 2 == total {
            let next = (i + 1..sorted.len()).find(|&j| w[j] > 0)?;
            return Some((sorted[i] + sorted[next]) / 2.0);
        }
    }
    None
}

/// Per group: the cases with a matched excess as (m, month index, cluster
/// index), sorted by m, for the two-way bootstrap.
type Members = Vec<(f64, usize, usize)>;

/// The two-way bootstrap of method@2: per draw, months and clusters are
/// picked with replacement; a case weighs (month picks) × (cluster picks).
/// Returns per group the draws of the median and of the share above zero,
/// and per contrast the draws of the difference of medians.
#[allow(clippy::type_complexity)]
fn two_way_draws(
    members: &[Members],
    n_months: usize,
    n_clusters: usize,
    enough: &[bool],
    pairs: &[(usize, usize)],
    draws: usize,
    seed: u64,
) -> (Vec<Vec<f64>>, Vec<Vec<f64>>, Vec<Vec<f64>>) {
    let g_n = members.len();
    let mut med = vec![Vec::new(); g_n];
    let mut share = vec![Vec::new(); g_n];
    let mut diff = vec![Vec::new(); pairs.len()];
    if n_months == 0 || n_clusters == 0 {
        return (med, share, diff);
    }
    let values: Vec<Vec<f64>> = members
        .iter()
        .map(|m| m.iter().map(|c| c.0).collect())
        .collect();
    let mut rng = Rng(seed);
    let mut month_w = vec![0u32; n_months];
    let mut cluster_w = vec![0u32; n_clusters];
    let mut w: Vec<u32> = Vec::new();
    let mut this_draw = vec![f64::NAN; g_n];
    for _ in 0..draws {
        month_w.iter_mut().for_each(|v| *v = 0);
        cluster_w.iter_mut().for_each(|v| *v = 0);
        for _ in 0..n_months {
            month_w[rng.below(n_months)] += 1;
        }
        for _ in 0..n_clusters {
            cluster_w[rng.below(n_clusters)] += 1;
        }
        for g in 0..g_n {
            this_draw[g] = f64::NAN;
            if !enough[g] {
                continue;
            }
            w.clear();
            let mut total: u64 = 0;
            let mut above: u64 = 0;
            for &(m, mo, cl) in &members[g] {
                let wi = month_w[mo] * cluster_w[cl];
                w.push(wi);
                total += u64::from(wi);
                if m > 0.0 {
                    above += u64::from(wi);
                }
            }
            if total == 0 {
                continue;
            }
            share[g].push(above as f64 / total as f64);
            if let Some(m) = weighted_median(&values[g], &w) {
                med[g].push(m);
                this_draw[g] = m;
            }
        }
        for (i, &(a, b)) in pairs.iter().enumerate() {
            diff[i].push(this_draw[a] - this_draw[b]);
        }
    }
    (med, share, diff)
}

/// Every figure of a study: per group at 252 and 63 days, then the
/// contrasts at 252 days. Groups found in the cases but not declared are
/// reported after the declared ones, never dropped. `two_way` selects
/// method@2's month × cluster bootstrap and its cluster minimum; otherwise
/// method@1's month bootstrap.
#[allow(clippy::too_many_arguments)]
pub fn compute_figures(
    groups: &[&str],
    contrasts: &[(&str, &str)],
    cases: &[CaseInput],
    yard: &Yardstick,
    draws: usize,
    seed: u64,
    k: usize,
    two_way: bool,
) -> Vec<Figure> {
    compute_figures_at(
        &[252, 63],
        groups,
        contrasts,
        cases,
        yard,
        draws,
        seed,
        k,
        two_way,
    )
}

/// [`compute_figures`] for the given horizons only.
#[allow(clippy::too_many_arguments)]
pub fn compute_figures_at(
    horizons: &[u32],
    groups: &[&str],
    contrasts: &[(&str, &str)],
    cases: &[CaseInput],
    yard: &Yardstick,
    draws: usize,
    seed: u64,
    k: usize,
    two_way: bool,
) -> Vec<Figure> {
    let mut names: Vec<String> = groups.iter().map(|g| g.to_string()).collect();
    for c in cases {
        if !names.contains(&c.group) {
            names.push(c.group.clone());
        }
    }
    let index: HashMap<&str, usize> = names
        .iter()
        .enumerate()
        .map(|(i, g)| (g.as_str(), i))
        .collect();
    let mut out = Vec::new();
    for &horizon in horizons {
        let g_n = names.len();
        let mut counts = vec![Counts::default(); g_n];
        let mut ms: Vec<Vec<f64>> = vec![Vec::new(); g_n];
        let mut xs: Vec<Vec<f64>> = vec![Vec::new(); g_n];
        let mut rs: Vec<Vec<f64>> = vec![Vec::new(); g_n];
        let mut sectors: Vec<Vec<f64>> = vec![Vec::new(); g_n];
        let mut ended63: Vec<Vec<f64>> = vec![Vec::new(); g_n];
        // month -> per group m values
        let mut by_month: BTreeMap<String, Vec<Vec<f64>>> = BTreeMap::new();
        // per group: (m, month, cluster) of the cases with a matched excess
        let mut keyed: Vec<Vec<(f64, String, String)>> = vec![Vec::new(); g_n];
        for c in cases {
            let g = index[c.group.as_str()];
            let n = &mut counts[g];
            n.population += 1;
            if c.delisted_252 {
                n.delisted += 1;
            }
            match c.status(horizon) {
                CaseStatus::NoSeries => {
                    n.no_series += 1;
                    match c.no_series_reason.as_deref() {
                        Some("not_in_file") => n.not_in_file += 1,
                        Some("series_mismatch") => n.series_mismatch += 1,
                        Some("series_unchecked") => n.series_unchecked += 1,
                        Some("no_ticker") => n.no_ticker += 1,
                        _ => {}
                    }
                }
                CaseStatus::NoEntry => n.no_entry += 1,
                CaseStatus::TooRecent => n.too_recent += 1,
                CaseStatus::Ended => {
                    n.ended += 1;
                    if let Some(r) = c.r63.filter(|v| v.is_finite()) {
                        ended63[g].push(r);
                    }
                }
                CaseStatus::Measured => {
                    n.measured += 1;
                    let month = c.month.as_deref().unwrap_or("");
                    if let Some(r) = c.r(horizon) {
                        rs[g].push(r);
                    }
                    let Some(x) = c.x(horizon).filter(|v| v.is_finite()) else {
                        n.no_cell += 1;
                        continue;
                    };
                    xs[g].push(x);
                    if let Some(s) = yard.sector(month, c.sic.as_deref(), horizon) {
                        sectors[g].push(x - s);
                    }
                    match yard.matched(month, c.band.as_deref(), horizon) {
                        Some(cell) => {
                            let m = x - cell;
                            ms[g].push(m);
                            let cluster = match &c.cluster {
                                Some(k) => format!("k:{k}"),
                                None => format!("case:{g}:{}", keyed[g].len()),
                            };
                            keyed[g].push((m, month.to_string(), cluster));
                            by_month
                                .entry(month.to_string())
                                .or_insert_with(|| vec![Vec::new(); g_n])[g]
                                .push(m);
                        }
                        None => n.no_cell += 1,
                    }
                }
            }
        }
        // Clusters per group: how many, and the largest one's share.
        let cluster_stats: Vec<(u64, Option<f64>)> = keyed
            .iter()
            .map(|cases| {
                let mut n: HashMap<&str, usize> = HashMap::new();
                for (_, _, k) in cases {
                    *n.entry(k.as_str()).or_default() += 1;
                }
                let top = n.values().max().copied();
                (
                    n.len() as u64,
                    top.map(|t| t as f64 / cases.len().max(1) as f64),
                )
            })
            .collect();
        let enough: Vec<bool> = ms
            .iter()
            .zip(&cluster_stats)
            .map(|(v, (cl, _))| {
                v.len() >= MIN_FOR_RANGES && (!two_way || *cl as usize >= MIN_CLUSTERS)
            })
            .collect();
        let pairs: Vec<(usize, usize)> = if horizon == 252 {
            contrasts
                .iter()
                .map(|(a, b)| (index[a], index[b]))
                .collect()
        } else {
            Vec::new()
        };
        if two_way {
            let mut month_ix: HashMap<String, usize> = HashMap::new();
            let mut cluster_ix: HashMap<String, usize> = HashMap::new();
            let mut members: Vec<Members> = vec![Vec::new(); g_n];
            for (g, cases) in keyed.iter().enumerate() {
                for (m, month, cl) in cases {
                    let n = month_ix.len();
                    let mo = *month_ix.entry(month.clone()).or_insert(n);
                    let n = cluster_ix.len();
                    let ci = *cluster_ix.entry(cl.clone()).or_insert(n);
                    members[g].push((*m, mo, ci));
                }
                members[g].sort_by(|a, b| a.0.total_cmp(&b.0));
            }
            let (meds, shares, diffs) = two_way_draws(
                &members,
                month_ix.len(),
                cluster_ix.len(),
                &enough,
                &pairs,
                draws,
                seed ^ u64::from(horizon),
            );
            push_figures(
                &mut out,
                &names,
                horizon,
                &counts,
                &mut ms,
                &mut xs,
                &mut rs,
                &mut sectors,
                &mut ended63,
                &enough,
                &cluster_stats,
                meds,
                shares,
                diffs,
                contrasts,
                &pairs,
                k,
            );
            continue;
        }
        // Bootstrap by entry month (method@1).
        let months: Vec<&Vec<Vec<f64>>> = by_month.values().collect();
        let mut med_draws: Vec<Vec<f64>> = vec![Vec::new(); g_n];
        let mut share_draws: Vec<Vec<f64>> = vec![Vec::new(); g_n];
        let mut contrast_draws: Vec<Vec<f64>> = vec![Vec::new(); contrasts.len()];
        if !months.is_empty() {
            let mut rng = Rng(seed ^ u64::from(horizon));
            let mut picks = vec![0usize; months.len()];
            let mut buf: Vec<f64> = Vec::new();
            let mut this_draw = vec![f64::NAN; g_n];
            for _ in 0..draws {
                for p in picks.iter_mut() {
                    *p = rng.below(months.len());
                }
                for g in 0..g_n {
                    this_draw[g] = f64::NAN;
                    if !enough[g] {
                        continue;
                    }
                    buf.clear();
                    for &p in &picks {
                        buf.extend_from_slice(&months[p][g]);
                    }
                    if let Some(s) = share_above_zero(&buf) {
                        share_draws[g].push(s);
                    }
                    if let Some(m) = median(&mut buf) {
                        med_draws[g].push(m);
                        this_draw[g] = m;
                    }
                }
                if horizon == 252 {
                    for (i, (a, b)) in contrasts.iter().enumerate() {
                        let (ia, ib) = (index[a], index[b]);
                        contrast_draws[i].push(this_draw[ia] - this_draw[ib]);
                    }
                }
            }
        }
        push_figures(
            &mut out,
            &names,
            horizon,
            &counts,
            &mut ms,
            &mut xs,
            &mut rs,
            &mut sectors,
            &mut ended63,
            &enough,
            &cluster_stats,
            med_draws,
            share_draws,
            contrast_draws,
            contrasts,
            &pairs,
            k,
        );
    }
    out
}

/// The figures of one horizon from the collected values and draws.
#[allow(clippy::too_many_arguments)]
fn push_figures(
    out: &mut Vec<Figure>,
    names: &[String],
    horizon: u32,
    counts: &[Counts],
    ms: &mut [Vec<f64>],
    xs: &mut [Vec<f64>],
    rs: &mut [Vec<f64>],
    sectors: &mut [Vec<f64>],
    ended63: &mut [Vec<f64>],
    enough: &[bool],
    cluster_stats: &[(u64, Option<f64>)],
    mut med_draws: Vec<Vec<f64>>,
    mut share_draws: Vec<Vec<f64>>,
    mut contrast_draws: Vec<Vec<f64>>,
    contrasts: &[(&str, &str)],
    pairs: &[(usize, usize)],
    k: usize,
) {
    let g_n = names.len();
    let mut medians: Vec<Option<f64>> = Vec::with_capacity(g_n);
    for g in 0..g_n {
        let m = median(&mut ms[g]);
        medians.push(m);
        out.push(Figure {
            scenario: None,
            kind: FigureKind::Group,
            grp: names[g].clone(),
            horizon,
            counts: counts[g],
            median_m: m,
            m_range: if enough[g] {
                range_of(std::mem::take(&mut med_draws[g]), k)
            } else {
                None
            },
            share_beat: share_above_zero(&ms[g]),
            share_range: if enough[g] {
                range_of(std::mem::take(&mut share_draws[g]), k)
            } else {
                None
            },
            median_x: median(&mut xs[g]),
            median_r: median(&mut rs[g]),
            median_sector_m: median(&mut sectors[g]),
            sector_n: sectors[g].len() as u64,
            ended_median_r63: median(&mut ended63[g]),
            ended_r63_n: ended63[g].len() as u64,
            clusters: cluster_stats[g].0,
            top_cluster_share: cluster_stats[g].1,
        });
    }
    for (i, ((a, b), &(ia, ib))) in contrasts.iter().zip(pairs).enumerate() {
        let both = enough[ia] && enough[ib];
        let mut c = counts[ia];
        let cb = counts[ib];
        c.population += cb.population;
        c.no_series += cb.no_series;
        c.no_entry += cb.no_entry;
        c.too_recent += cb.too_recent;
        c.ended += cb.ended;
        c.measured += cb.measured;
        c.no_cell += cb.no_cell;
        let top = match (cluster_stats[ia].1, cluster_stats[ib].1) {
            (Some(x), Some(y)) => Some(x.max(y)),
            _ => None,
        };
        out.push(Figure {
            scenario: None,
            kind: FigureKind::Contrast,
            grp: format!("{a} - {b}"),
            horizon,
            counts: c,
            median_m: medians[ia].zip(medians[ib]).map(|(x, y)| x - y),
            m_range: if both {
                range_of(std::mem::take(&mut contrast_draws[i]), k)
            } else {
                None
            },
            share_beat: None,
            share_range: None,
            median_x: None,
            median_r: None,
            median_sector_m: None,
            sector_n: 0,
            ended_median_r63: None,
            ended_r63_n: 0,
            clusters: cluster_stats[ia].0.min(cluster_stats[ib].0),
            top_cluster_share: top,
        });
    }
}

/// method@4: the cases of one scenario. A case that is not measured at 252 days, whose issuer was
/// delisted within 365 days and whose SPY horizon is complete gets the assumed whole-horizon
/// return `r`, on SPY's entry month and with no size band (matched on the month alone). Returns
/// the inputs and how many cases were given a return.
pub fn scenario_inputs(cases: &[CaseInput], r: f64) -> (Vec<CaseInput>, usize) {
    let mut added = 0;
    let out = cases
        .iter()
        .map(|c| {
            let mut c = c.clone();
            if c.delisted_252 && c.status(252) != CaseStatus::Measured {
                if let (Some(month), Some(spy)) = (c.spy_month.clone(), c.spy_r252) {
                    c.has_series = true;
                    c.entry = true;
                    c.old252 = true;
                    c.month = Some(month);
                    c.band = Some("unknown".into());
                    c.r252 = Some(r);
                    c.x252 = Some(r - spy);
                    c.no_series_reason = None;
                    added += 1;
                }
            }
            c
        })
        .collect();
    (out, added)
}

/// method@4: the 252-day figures of every scenario, groups and contrasts, same seed and `k`.
#[allow(clippy::too_many_arguments)]
pub fn compute_sensitivity(
    groups: &[&str],
    contrasts: &[(&str, &str)],
    cases: &[CaseInput],
    yard: &Yardstick,
    draws: usize,
    seed: u64,
    k: usize,
    two_way: bool,
) -> Vec<Figure> {
    let mut out = Vec::new();
    for (label, r) in SCENARIOS {
        let (inputs, _) = scenario_inputs(cases, *r);
        for mut f in compute_figures_at(
            &[252],
            groups,
            contrasts,
            &inputs,
            yard,
            draws,
            seed,
            k,
            two_way,
        ) {
            f.scenario = Some((*label).to_string());
            out.push(f);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Database part.

/// One case of a run, as stored and written to `cases.csv` (no prices).
#[derive(Debug, Clone)]
pub struct CaseRecord {
    pub grp: String,
    pub kind: String,
    pub reference: String,
    pub issuer_cik: Option<i64>,
    pub known_on: String,
    pub entry_day: Option<String>,
    /// At 252 days.
    pub status: CaseStatus,
    pub size_band: Option<String>,
    pub receipt: Option<String>,
    /// method@2 cluster key (company CIK, Bioguide id, manager CIK).
    pub cluster: Option<String>,
}

/// The result of `run_study`.
#[derive(Debug)]
pub struct StudyRun {
    pub run_id: i64,
    pub study_id: String,
    pub method: String,
    pub spec_sha256: String,
    pub ledger_date: Option<String>,
    pub price_end: String,
    pub draws: usize,
    pub seed: u64,
    pub comparisons: usize,
    /// method@2: the study's cluster unit.
    pub cluster: Option<String>,
    pub seconds: f64,
    pub figures: Vec<Figure>,
    pub cases: Vec<CaseRecord>,
    /// When the run was stored (set when read back from the database).
    pub run_at: String,
    /// True when computed on a price file without delisted securities (Stooq).
    pub survivors_only: bool,
}

/// Market value at entry `t` via `M̂(t) = S₀ × P₀ × close(t) / close(t₀)`.
/// Since `adj.factor = raw_price(t₀) / close(t₀)` (or `raw_close(t₀) / close(t₀)`),
/// `S₀ × adj.factor × close(t)` equals `M̂(t)` and cancels all future splits
/// and dividends after `t` identically (finding #1).
pub(crate) const SIZE_BAND: &str = "CASE WHEN sh.shares IS NULL THEN 'unknown'
            WHEN sh.shares * adj.factor * en.close < 3e8 THEN 'micro'
            WHEN sh.shares * adj.factor * en.close < 2e9 THEN 'small'
            WHEN sh.shares * adj.factor * en.close < 1e10 THEN 'mid'
            ELSE 'large' END";

/// Latest shares-outstanding count public on or before `known_on` (finding #6):
/// prefers `companyfacts` rows carrying exact `known_on <= t`, falling back to
/// `issuer_shares` (`dei:`/`cover:`/`invented` with `as_of <= t - 30`, or
/// `us-gaap:` with `as_of <= t - 100` to exclude late comparative restatements).
pub(crate) fn shares_lateral(cik: &str, known_on: &str) -> String {
    format!(
        "LEFT JOIN LATERAL (
    SELECT shares, as_of FROM (
        SELECT f.shares, f.as_of, 0 AS prio, f.known_on AS pub_day,
               (f.concept LIKE 'dei:%') AS is_dei
        FROM shares_outstanding_fact f
        WHERE f.cik = {cik}
          AND f.known_on IS NOT NULL
          AND f.known_on <= {known_on}
          AND f.as_of >= {known_on} - INTERVAL '15 months'
        UNION ALL
        SELECT s.shares, s.as_of, 1 AS prio, s.as_of AS pub_day,
               (s.concept LIKE 'dei:%') AS is_dei
        FROM issuer_shares s
        WHERE s.issuer_cik = {cik}
          AND s.as_of >= {known_on} - INTERVAL '15 months'
          AND (
              (s.concept NOT LIKE 'us-gaap:%' AND s.as_of <= {known_on} - 30)
              OR (s.concept LIKE 'us-gaap:%' AND s.as_of <= {known_on} - 100)
          )
    ) cand
    ORDER BY prio, pub_day DESC, as_of DESC, is_dei DESC
    LIMIT 1
) sh ON true"
    )
}

/// Unadjusted-to-adjusted price ratio `P₀ / close(t₀)` at `t₀ = sh.as_of`
/// (from `price_daily.raw_close` when present, else `price_adjustment`).
pub(crate) fn adj_lateral(cik: &str, symbol: &str) -> String {
    format!(
        "LEFT JOIN LATERAL (
    SELECT coalesce(
        (SELECT p0.raw_close / p0.close FROM price_daily p0
         WHERE p0.symbol = {symbol} AND p0.day <= sh.as_of AND p0.raw_close IS NOT NULL AND p0.close > 0
         ORDER BY p0.day DESC LIMIT 1),
        (SELECT pa.factor FROM price_adjustment pa
         WHERE pa.issuer_cik = {cik} AND pa.symbol = {symbol} AND pa.from_day <= sh.as_of
         ORDER BY pa.from_day DESC LIMIT 1),
        (SELECT pa.factor FROM price_adjustment pa
         WHERE pa.issuer_cik = {cik} AND pa.symbol = {symbol}
         ORDER BY pa.from_day ASC LIMIT 1),
        1.0::float8
    ) AS factor
) adj ON true"
    )
}

fn baseline_rows(client: &mut Client) -> Result<Vec<BaselineRow>, StoreError> {
    let sql = format!(
        "SELECT to_char(o.entry_day, 'YYYY-MM'), {SIZE_BAND}, sic.sic, o.x252, o.x63
FROM outcome o
JOIN issuer_price_series ips ON ips.issuer_cik = o.issuer_cik AND ips.status IN ('ok', 'ok_adjusted')
JOIN price_daily en ON en.symbol = ips.symbol AND en.day = o.entry_day
{shares}
{adj}
LEFT JOIN issuer_sic sic ON sic.cik = o.issuer_cik
WHERE o.family = 'baseline.any_month'",
        shares = shares_lateral("o.issuer_cik", "o.known_on"),
        adj = adj_lateral("o.issuer_cik", "ips.symbol"),
    );
    Ok(client
        .query(&sql, &[])?
        .iter()
        .map(|r| BaselineRow {
            month: r.get(0),
            band: r.get(1),
            sic: r.get(2),
            x252: r.get(3),
            x63: r.get(4),
        })
        .collect())
}

struct LoadedCase {
    input: CaseInput,
    record: CaseRecord,
}

fn study_cases(
    client: &mut Client,
    def: &StudyDef,
    price_end: &str,
) -> Result<Vec<LoadedCase>, StoreError> {
    let sql = format!(
        "WITH spy_cal AS (
    SELECT day, n, close,
           coalesce(lag(day, 5) OVER (ORDER BY n), day - 10) AS stale_floor
    FROM price_daily
    WHERE symbol = $2
),
pop AS ({pop})
SELECT p.kind, p.ref, p.grp, p.issuer_cik, p.known_on::text, p.receipt,
       (ips.status IN ('ok', 'ok_adjusted')) AS has_series,
       coalesce(o.entry_day, en_fb.day)::text AS entry_day,
       (m252.day IS NOT NULL) AS old252,
       (m63.day IS NOT NULL) AS old63,
       coalesce(o.r252, CASE WHEN en_fb.close > 0 THEN p252_fb.close / en_fb.close - 1 END) AS r252,
       coalesce(o.x252, CASE WHEN en_fb.close > 0 AND me.close > 0
                             THEN (p252_fb.close / en_fb.close) - (m252.close / me.close) END) AS x252,
       coalesce(o.r63, CASE WHEN en_fb.close > 0 THEN p63_fb.close / en_fb.close - 1 END) AS r63,
       coalesce(o.x63, CASE WHEN en_fb.close > 0 AND me.close > 0
                            THEN (p63_fb.close / en_fb.close) - (m63.close / me.close) END) AS x63,
       to_char(coalesce(o.entry_day, en_fb.day), 'YYYY-MM'),
       CASE WHEN coalesce(o.entry_day, en_fb.day) IS NULL OR en.close IS NULL THEN NULL ELSE {SIZE_BAND} END,
       sic.sic, {cluster},
       CASE
           WHEN ips.status IN ('ok', 'ok_adjusted') THEN NULL
           WHEN ips.status = 'mismatch' THEN 'series_mismatch'
           WHEN ips.status = 'unchecked' THEN 'series_unchecked'
           WHEN EXISTS (SELECT 1 FROM ownership_issuer oi WHERE oi.issuer_cik = p.issuer_cik
                        AND oi.ticker IS NOT NULL AND btrim(oi.ticker) <> '')
                OR EXISTS (SELECT 1 FROM sec_company sc WHERE sc.cik = p.issuer_cik
                           AND sc.ticker IS NOT NULL AND btrim(sc.ticker) <> '')
               THEN 'not_in_file'
           ELSE 'no_ticker'
       END AS no_series_reason,
       EXISTS (
           SELECT 1 FROM delisting dl
           WHERE dl.issuer_cik = p.issuer_cik
             AND dl.known_on > p.known_on
             AND dl.known_on <= p.known_on + 365
       ) AS delisted_252,
       to_char(se.day, 'YYYY-MM') AS spy_month,
       CASE WHEN se252.day IS NOT NULL AND se.close > 0 THEN se252.close / se.close - 1 END AS spy_r252
FROM pop p
LEFT JOIN issuer_price_series ips ON ips.issuer_cik = p.issuer_cik
LEFT JOIN outcome o ON o.kind = p.kind AND o.ref = p.ref AND o.known_on = p.known_on
LEFT JOIN LATERAL (
    SELECT day, close FROM price_daily
    WHERE symbol = ips.symbol AND day > p.known_on ORDER BY day LIMIT 1
) en_fb ON o.entry_day IS NULL AND ips.status IN ('ok', 'ok_adjusted') AND en_fb.day <= p.known_on + 10
LEFT JOIN price_daily en ON en.symbol = ips.symbol AND en.day = coalesce(o.entry_day, en_fb.day)
LEFT JOIN LATERAL (
    SELECT n, close FROM spy_cal
    WHERE day >= coalesce(o.entry_day, en_fb.day) ORDER BY day LIMIT 1
) me ON coalesce(o.entry_day, en_fb.day) IS NOT NULL
LEFT JOIN LATERAL (
    SELECT n, day, close FROM spy_cal
    WHERE day > p.known_on AND day <= p.known_on + 10 ORDER BY day LIMIT 1
) se ON true
LEFT JOIN spy_cal se252 ON se252.n = se.n + 252
LEFT JOIN spy_cal m63  ON m63.n  = me.n + 63
LEFT JOIN spy_cal m252 ON m252.n = me.n + 252
LEFT JOIN LATERAL (
    SELECT close FROM price_daily
    WHERE symbol = ips.symbol AND day <= m63.day AND day >= m63.stale_floor
    ORDER BY day DESC LIMIT 1
) p63_fb ON o.entry_day IS NULL AND m63.day IS NOT NULL AND ips.status IN ('ok', 'ok_adjusted')
LEFT JOIN LATERAL (
    SELECT close FROM price_daily
    WHERE symbol = ips.symbol AND day <= m252.day AND day >= m252.stale_floor
    ORDER BY day DESC LIMIT 1
) p252_fb ON o.entry_day IS NULL AND m252.day IS NOT NULL AND ips.status IN ('ok', 'ok_adjusted')
{shares}
{adj}
LEFT JOIN issuer_sic sic ON sic.cik = p.issuer_cik
ORDER BY p.kind, p.ref",
        pop = def.population.replace("$1", "$1::text::date"),
        shares = shares_lateral("p.issuer_cik", "p.known_on"),
        adj = adj_lateral("p.issuer_cik", "ips.symbol"),
        cluster = match def.cluster {
            Some("company") => "p.issuer_cik::text",
            Some(_) => "p.cluster::text",
            None => "NULL::text",
        },
    );
    let rows = client.query(&sql, &[&price_end, &BENCHMARK])?;
    Ok(rows
        .iter()
        .map(|r| {
            let entry_day: Option<String> = r.get(7);
            let input = CaseInput {
                group: r.get(2),
                has_series: r.get::<_, Option<bool>>(6).unwrap_or(false),
                entry: entry_day.is_some(),
                old252: r.get(8),
                old63: r.get(9),
                r252: r.get(10),
                x252: r.get(11),
                r63: r.get(12),
                x63: r.get(13),
                month: r.get(14),
                band: r.get(15),
                sic: r.get(16),
                cluster: r.get(17),
                no_series_reason: r.get(18),
                delisted_252: r.get(19),
                spy_month: r.get(20),
                spy_r252: r.get(21),
            };
            let record = CaseRecord {
                grp: input.group.clone(),
                kind: r.get(0),
                reference: r.get(1),
                issuer_cik: r.get(3),
                known_on: r.get(4),
                entry_day,
                status: input.status(252),
                size_band: input.band.clone(),
                receipt: r.get(5),
                cluster: input.cluster.clone(),
            };
            LoadedCase { input, record }
        })
        .collect())
}

/// Runs one study on the loaded ledger and prices, stores the run (figures
/// for every run; cases for the latest run of the study only) and returns it.
pub fn run_study(client: &mut Client, def: &StudyDef) -> Result<StudyRun, StoreError> {
    run_study_with(client, def, DRAWS)
}

/// Loads the ordinary-month yardstick once from `outcome`, so running multiple
/// studies (`oe study all`) does not rebuild it for each study.
pub fn load_yardstick(client: &mut Client) -> Result<Yardstick, StoreError> {
    check_schema(client)?;
    Ok(Yardstick::from_rows(&baseline_rows(client)?))
}

/// [`run_study`] with another number of draws (tests).
pub fn run_study_with(
    client: &mut Client,
    def: &StudyDef,
    draws: usize,
) -> Result<StudyRun, StoreError> {
    let yard = load_yardstick(client)?;
    run_study_with_yardstick(client, def, draws, &yard)
}

/// Everything a run computes before anything is stored.
struct Computed {
    price_end: String,
    ledger_date: Option<String>,
    loaded: Vec<LoadedCase>,
    figures: Vec<Figure>,
    k: usize,
    seed: u64,
}

fn compute_study(
    client: &mut Client,
    def: &StudyDef,
    draws: usize,
    yard: &Yardstick,
) -> Result<Computed, StoreError> {
    check_schema(client)?;
    let price_end: Option<String> = client
        .query_one(
            "SELECT max(day)::text FROM price_daily WHERE symbol = $1",
            &[&BENCHMARK],
        )?
        .get(0);
    let Some(price_end) = price_end else {
        return Err(StoreError::Io(std::io::Error::other(
            "no prices imported (oe prices-import, then oe outcomes-build)",
        )));
    };
    let ledger_date: Option<String> = client
        .query_one(
            "SELECT max((accepted_at AT TIME ZONE 'America/New_York')::date)::text FROM filing",
            &[],
        )?
        .get(0);
    let loaded = study_cases(client, def, &price_end)?;
    let inputs: Vec<CaseInput> = loaded.iter().map(|c| c.input.clone()).collect();
    let k = def.comparisons();
    let seed = def.seed();
    let mut figures = compute_figures(
        def.groups,
        def.contrasts,
        &inputs,
        yard,
        draws,
        seed,
        k,
        def.two_way(),
    );
    if def.method == METHOD_V4 {
        figures.extend(compute_sensitivity(
            def.groups,
            def.contrasts,
            &inputs,
            yard,
            draws,
            seed,
            k,
            def.two_way(),
        ));
    }
    Ok(Computed {
        price_end,
        ledger_date,
        loaded,
        figures,
        k,
        seed,
    })
}

pub fn run_study_with_yardstick(
    client: &mut Client,
    def: &StudyDef,
    draws: usize,
    yard: &Yardstick,
) -> Result<StudyRun, StoreError> {
    let started = std::time::Instant::now();
    let Computed {
        price_end,
        ledger_date,
        loaded,
        figures,
        k,
        seed,
    } = compute_study(client, def, draws, yard)?;
    if loaded.is_empty() {
        // A study is registered on one version of a rule. Once the feed carries
        // the next version it has no cases: keep the last run, do not store an
        // empty one over it.
        return Err(StoreError::Io(std::io::Error::other(format!(
            "{} has no cases in the ledger now (its rule version may have been replaced); nothing was stored",
            def.id()
        ))));
    }
    let cases: Vec<CaseRecord> = loaded.into_iter().map(|c| c.record).collect();
    let seconds = started.elapsed().as_secs_f64();

    let survivors_only = true;
    let mut tx = client.transaction()?;
    let run_id: i64 = tx
        .query_one(
            "INSERT INTO study_run (study_id, method, spec_sha256, ledger_date, price_end, draws, seed,
                                    comparisons, seconds, cluster, survivors_only)
             VALUES ($1, $2, $3, $4::text::date, $5::text::date, $6, $7, $8, $9, $10, $11) RETURNING run_id",
            &[
                &def.id(),
                &def.method,
                &def.spec_sha256(),
                &ledger_date,
                &price_end,
                &(draws as i32),
                &(seed as i64),
                &(k as i32),
                &seconds,
                &def.cluster,
                &survivors_only,
            ],
        )?
        .get(0);
    for f in &figures {
        let kind = match f.kind {
            FigureKind::Group => "group",
            FigureKind::Contrast => "contrast",
        };
        let c = f.counts;
        let lo = |r: Option<Range>| r.map(|r| r.lo);
        let hi = |r: Option<Range>| r.map(|r| r.hi);
        let alo = |r: Option<Range>| r.map(|r| r.adj_lo);
        let ahi = |r: Option<Range>| r.map(|r| r.adj_hi);
        tx.execute(
            "INSERT INTO study_figure (run_id, kind, grp, horizon, population, no_series,
                 not_in_file, series_mismatch, series_unchecked, no_ticker, no_entry,
                 too_recent, ended, delisted, measured, no_cell, median_m, m_lo, m_hi, m_adj_lo, m_adj_hi,
                 share_beat, share_lo, share_hi, share_adj_lo, share_adj_hi, median_x, median_r,
                 median_sector_m, sector_n, ended_median_r63, ended_r63_n, clusters, top_cluster_share,
                 scenario)
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,$22,
                     $23,$24,$25,$26,$27,$28,$29,$30,$31,$32,$33,$34,$35)",
            &[
                &run_id,
                &kind,
                &f.grp,
                &(f.horizon as i32),
                &(c.population as i64),
                &(c.no_series as i64),
                &(c.not_in_file as i64),
                &(c.series_mismatch as i64),
                &(c.series_unchecked as i64),
                &(c.no_ticker as i64),
                &(c.no_entry as i64),
                &(c.too_recent as i64),
                &(c.ended as i64),
                &(c.delisted as i64),
                &(c.measured as i64),
                &(c.no_cell as i64),
                &f.median_m,
                &lo(f.m_range),
                &hi(f.m_range),
                &alo(f.m_range),
                &ahi(f.m_range),
                &f.share_beat,
                &lo(f.share_range),
                &hi(f.share_range),
                &alo(f.share_range),
                &ahi(f.share_range),
                &f.median_x,
                &f.median_r,
                &f.median_sector_m,
                &(f.sector_n as i64),
                &f.ended_median_r63,
                &(f.ended_r63_n as i64),
                &(f.clusters as i64),
                &f.top_cluster_share,
                &f.scenario,
            ],
        )?;
    }
    tx.execute(
        "DELETE FROM study_case WHERE run_id IN (SELECT run_id FROM study_run WHERE study_id = $1)",
        &[&def.id()],
    )?;
    {
        use std::io::Write as _;
        let mut w = tx.copy_in(
            "COPY study_case (run_id, grp, kind, ref, issuer_cik, known_on, entry_day, status,
                              size_band, receipt, cluster) FROM STDIN",
        )?;
        let opt = |v: &Option<String>| v.as_deref().map_or("\\N".to_string(), copy_field);
        let mut line = String::new();
        for c in &cases {
            line.clear();
            let _ = writeln!(
                line,
                "{run_id}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                copy_field(&c.grp),
                copy_field(&c.kind),
                copy_field(&c.reference),
                c.issuer_cik.map_or("\\N".to_string(), |v| v.to_string()),
                copy_field(&c.known_on),
                opt(&c.entry_day),
                c.status.as_str(),
                opt(&c.size_band),
                opt(&c.receipt),
                opt(&c.cluster),
            );
            w.write_all(line.as_bytes())?;
        }
        w.finish()?;
    }
    tx.commit()?;
    Ok(StudyRun {
        run_id,
        study_id: def.id(),
        method: def.method.to_string(),
        spec_sha256: def.spec_sha256(),
        ledger_date,
        price_end,
        draws,
        seed,
        comparisons: k,
        cluster: def.cluster.map(str::to_string),
        seconds,
        figures,
        cases,
        run_at: String::new(),
        survivors_only,
    })
}

/// What re-running a study on the current ledger and prices says about its stored run.
#[derive(Debug, Clone, PartialEq)]
pub enum Verification {
    /// The study has never been run.
    NoStoredRun,
    /// The spec text changed since the stored run (a changed spec is a new version).
    SpecChanged { stored: String, current: String },
    /// The ledger or the price file moved since the stored run, so the two cannot be compared.
    Stale {
        stored_ledger: Option<String>,
        stored_price_end: String,
        ledger: Option<String>,
        price_end: String,
    },
    /// Same ledger, prices and spec: every figure and the case count are identical.
    Same { figures: usize, cases: usize },
    /// Same inputs, different result. One line per difference.
    Differs(Vec<String>),
}

impl Verification {
    /// The two states that mean "this study does not reproduce".
    pub fn is_failure(&self) -> bool {
        matches!(
            self,
            Self::NoStoredRun | Self::SpecChanged { .. } | Self::Differs(_)
        )
    }
}

fn figure_key(f: &Figure) -> (Option<String>, u32, u8, String) {
    (
        f.scenario.clone(),
        f.horizon,
        if f.kind == FigureKind::Group { 0 } else { 1 },
        f.grp.clone(),
    )
}

/// Recomputes a study (same draws and seed as its stored run) and compares every figure and the
/// number of cases with the stored run. Nothing is stored. This is the Gate 4 check: the same
/// ledger, price file and spec must give the same result.
pub fn verify_study(
    client: &mut Client,
    def: &StudyDef,
    yard: &Yardstick,
) -> Result<Verification, StoreError> {
    let Some(stored) = crate::study_read::latest_run(client, &def.id())? else {
        return Ok(Verification::NoStoredRun);
    };
    let current = def.spec_sha256();
    if stored.spec_sha256 != current {
        return Ok(Verification::SpecChanged {
            stored: stored.spec_sha256,
            current,
        });
    }
    let now = compute_study(client, def, stored.draws, yard)?;
    if stored.ledger_date != now.ledger_date || stored.price_end != now.price_end {
        return Ok(Verification::Stale {
            stored_ledger: stored.ledger_date,
            stored_price_end: stored.price_end,
            ledger: now.ledger_date,
            price_end: now.price_end,
        });
    }
    let stored_cases: i64 = client
        .query_one(
            "SELECT count(*) FROM study_case WHERE run_id = $1",
            &[&stored.run_id],
        )?
        .get(0);
    let mut diffs = Vec::new();
    if stored_cases as usize != now.loaded.len() {
        diffs.push(format!(
            "cases: stored {stored_cases}, now {}",
            now.loaded.len()
        ));
    }
    let by_key: std::collections::BTreeMap<_, _> =
        stored.figures.iter().map(|f| (figure_key(f), f)).collect();
    for f in &now.figures {
        match by_key.get(&figure_key(f)) {
            None => diffs.push(format!("{} at {} days: not stored", f.grp, f.horizon)),
            Some(old) if *old != f => diffs.push(format!(
                "{} at {} days: stored {:?}, now {:?}",
                f.grp, f.horizon, old, f
            )),
            Some(_) => {}
        }
    }
    if by_key.len() != now.figures.len() {
        diffs.push(format!(
            "figures: stored {}, now {}",
            by_key.len(),
            now.figures.len()
        ));
    }
    Ok(if diffs.is_empty() {
        Verification::Same {
            figures: now.figures.len(),
            cases: now.loaded.len(),
        }
    } else {
        Verification::Differs(diffs)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn case(group: &str, month: &str, x: f64) -> CaseInput {
        CaseInput {
            group: group.into(),
            has_series: true,
            entry: true,
            old252: true,
            old63: true,
            month: Some(month.into()),
            band: Some("small".into()),
            sic: Some("3570".into()),
            cluster: None,
            r252: Some(x + 0.05),
            x252: Some(x),
            r63: Some(x / 4.0),
            x63: Some(x / 4.0),
            no_series_reason: None,
            delisted_252: false,
            spy_month: None,
            spy_r252: None,
        }
    }

    fn flat_yardstick(months: &[&str]) -> Yardstick {
        let rows: Vec<BaselineRow> = months
            .iter()
            .map(|m| BaselineRow {
                month: m.to_string(),
                band: "small".into(),
                sic: Some("3570".into()),
                x252: Some(0.0),
                x63: Some(0.0),
            })
            .collect();
        Yardstick::from_rows(&rows)
    }

    fn delisted(group: &str, month: &str) -> CaseInput {
        CaseInput {
            group: group.into(),
            has_series: false,
            entry: false,
            old252: false,
            old63: false,
            no_series_reason: Some("not_in_file".into()),
            delisted_252: true,
            spy_month: Some(month.into()),
            spy_r252: Some(0.10),
            ..CaseInput::default()
        }
    }

    #[test]
    fn a_scenario_gives_only_delisted_unmeasured_cases_a_return() {
        let mut cases = vec![case("a", "2022-01", 0.05), delisted("a", "2022-02")];
        // delisted but measured: left alone
        let mut measured_delisted = case("a", "2022-03", 0.07);
        measured_delisted.delisted_252 = true;
        cases.push(measured_delisted);
        // not delisted and not in the file: left alone
        let mut plain = delisted("a", "2022-04");
        plain.delisted_252 = false;
        cases.push(plain);
        // delisted but the SPY horizon is not complete: left alone
        let mut recent = delisted("a", "2022-05");
        recent.spy_r252 = None;
        cases.push(recent);
        let (out, added) = scenario_inputs(&cases, -0.30);
        assert_eq!(added, 1);
        assert_eq!(out[0].x252, Some(0.05), "a measured case is unchanged");
        let d = &out[1];
        assert_eq!(d.status(252), CaseStatus::Measured);
        assert_eq!(d.month.as_deref(), Some("2022-02"));
        assert_eq!(d.band.as_deref(), Some("unknown"));
        assert_eq!(d.r252, Some(-0.30));
        assert!(
            (d.x252.unwrap() - (-0.30 - 0.10)).abs() < 1e-12,
            "assumed minus SPY"
        );
        assert_eq!(out[2].x252, Some(0.07));
        assert_eq!(out[3].status(252), CaseStatus::NoSeries);
        assert_eq!(out[4].status(252), CaseStatus::NoSeries);
    }

    #[test]
    fn sensitivity_figures_follow_the_scenario_and_leave_the_base_alone() {
        let months = [
            "2022-01", "2022-02", "2022-03", "2022-04", "2022-05", "2022-06", "2022-07", "2022-08",
            "2022-09", "2022-10", "2022-11", "2022-12",
        ];
        let yard = flat_yardstick(&months);
        let mut cases = Vec::new();
        for i in 0..80 {
            cases.push(case("g", months[i % 12], 0.02));
        }
        for i in 0..20 {
            cases.push(delisted("g", months[i % 12]));
        }
        let base = compute_figures(&["g"], &[], &cases, &yard, 200, 7, 1, false);
        let base_g = base.iter().find(|f| f.horizon == 252).unwrap();
        assert_eq!(base_g.counts.measured, 80);
        assert_eq!(base_g.counts.delisted, 20);
        assert!(base.iter().all(|f| f.scenario.is_none()));
        let sens = compute_sensitivity(&["g"], &[], &cases, &yard, 200, 7, 1, false);
        let labels: Vec<_> = sens.iter().filter_map(|f| f.scenario.as_deref()).collect();
        assert_eq!(labels, ["-100%", "-30%", "0%"]);
        assert!(sens.iter().all(|f| f.horizon == 252));
        let med = |l: &str| {
            sens.iter()
                .find(|f| f.scenario.as_deref() == Some(l))
                .unwrap()
        };
        assert!(
            sens.iter().all(|f| f.counts.measured == 100),
            "all 20 added"
        );
        // 80 cases at +2% and 20 at (r - 10%) over a flat yardstick: the median is +2% in every
        // scenario, but the 20 added cases pull the lower tail, not the median.
        assert!((med("-100%").median_m.unwrap() - 0.02).abs() < 1e-12);
        let low = med("-100%").m_range.unwrap();
        let high = med("0%").m_range.unwrap();
        assert!(
            low.lo <= high.lo + 1e-12,
            "a worse scenario cannot raise the lower end"
        );
    }

    #[test]
    fn every_spec_names_its_study_and_method() {
        assert!(METHOD_SPEC.contains(&format!("`{METHOD}`")));
        assert!(METHOD_V2_SPEC.contains(&format!("`{METHOD_V2}`")));
        assert!(METHOD_V3_SPEC.contains(&format!("`{METHOD_V3}`")));
        assert!(METHOD_V4_SPEC.contains(&format!("`{METHOD_V4}`")));
        for d in STUDIES {
            assert!(
                [METHOD, METHOD_V2, METHOD_V3, METHOD_V4].contains(&d.method),
                "{}",
                d.name
            );
            assert_eq!(d.two_way(), d.method != METHOD, "{}", d.name);
            if let Some(c) = d.cluster {
                assert!(
                    d.spec.contains("**Cluster:**") && d.spec.contains(c),
                    "{}: the spec names its cluster",
                    d.name
                );
            }
            let first = d.spec.lines().next().unwrap_or("");
            assert_eq!(first, format!("# Study `{}`", d.id()), "{}", d.name);
            assert!(
                d.spec.contains(&format!("**Method:** `{}`", d.method)),
                "{}",
                d.name
            );
            assert!(
                d.spec.contains(&format!(
                    "k = {} groups + {} contrast",
                    d.groups.len(),
                    d.contrasts.len()
                )),
                "{}: the spec states k",
                d.name
            );
            for (a, b) in d.contrasts {
                assert!(d.groups.contains(a) && d.groups.contains(b));
            }
            for g in d.groups {
                assert!(
                    d.spec.contains(&format!("`{g}`")),
                    "{}: group {g} in the spec",
                    d.name
                );
            }
            assert!(find_study(d.name).is_some() && find_study(&d.id()).is_some());
        }
        assert!(find_study("insider.buy_by_role@9").is_none());
    }

    #[test]
    fn spec_hash_ignores_line_endings() {
        let d = &STUDIES[0];
        let crlf = d.spec.replace('\n', "\r\n");
        assert_eq!(
            oe_core::sha256_hex(crlf.replace('\r', "").as_bytes()),
            d.spec_sha256()
        );
    }

    #[test]
    fn statuses_are_counted_in_method_order() {
        let mut c = case("a", "2020-01", 0.1);
        assert_eq!(c.status(252), CaseStatus::Measured);
        c.r252 = None;
        assert_eq!(c.status(252), CaseStatus::Ended);
        assert_eq!(c.status(63), CaseStatus::Measured);
        c.old252 = false;
        assert_eq!(c.status(252), CaseStatus::TooRecent);
        c.entry = false;
        assert_eq!(c.status(252), CaseStatus::NoEntry);
        c.has_series = false;
        assert_eq!(c.status(252), CaseStatus::NoSeries);
    }

    #[test]
    fn matched_cell_falls_back_to_the_month_when_size_is_unknown() {
        let rows = vec![
            BaselineRow {
                month: "2020-01".into(),
                band: "small".into(),
                sic: Some("3570".into()),
                x252: Some(0.10),
                x63: None,
            },
            BaselineRow {
                month: "2020-01".into(),
                band: "large".into(),
                sic: Some("6022".into()),
                x252: Some(-0.10),
                x63: None,
            },
            BaselineRow {
                month: "2020-01".into(),
                band: "unknown".into(),
                sic: None,
                x252: Some(0.30),
                x63: None,
            },
        ];
        let y = Yardstick::from_rows(&rows);
        assert_eq!(y.matched("2020-01", Some("small"), 252), Some(0.10));
        assert_eq!(y.matched("2020-01", Some("large"), 252), Some(-0.10));
        // Unknown band: the month over every row (median of 0.10, -0.10, 0.30).
        assert_eq!(y.matched("2020-01", Some("unknown"), 252), Some(0.10));
        assert_eq!(
            y.matched("2020-01", Some("mid"), 252),
            Some(0.10),
            "empty cell -> month"
        );
        assert_eq!(y.matched("2020-02", Some("small"), 252), None);
        assert_eq!(y.sector("2020-01", Some("6022"), 252), Some(-0.10));
        assert_eq!(y.sector("2020-01", None, 252), None);
        assert_eq!(y.matched("2020-01", Some("small"), 63), None);
    }

    #[test]
    fn figures_are_deterministic_and_ranges_bracket_the_median() {
        let months: Vec<String> = (1..=60)
            .map(|i| format!("{}-{:02}", 2015 + (i - 1) / 12, (i - 1) % 12 + 1))
            .collect();
        let mrefs: Vec<&str> = months.iter().map(|s| s.as_str()).collect();
        let y = flat_yardstick(&mrefs);
        let mut cases = Vec::new();
        for (i, m) in months.iter().enumerate() {
            for j in 0..5 {
                let noise = ((i * 7 + j * 13) % 11) as f64 / 100.0 - 0.05;
                cases.push(case("good", m, 0.10 + noise));
                cases.push(case("plain", m, noise));
            }
        }
        // A few cases that ended, one too recent, one without a series.
        let mut e = case("good", "2015-01", 0.0);
        e.r252 = None;
        e.x252 = None;
        cases.push(e);
        let mut t = case("plain", "2019-12", 0.0);
        t.old252 = false;
        cases.push(t);
        let mut n = case("plain", "2019-12", 0.0);
        n.has_series = false;
        cases.push(n);

        let groups = ["good", "plain", "empty"];
        let contrasts = [("good", "plain")];
        let a = compute_figures(&groups, &contrasts, &cases, &y, 500, 42, 4, false);
        let b = compute_figures(&groups, &contrasts, &cases, &y, 500, 42, 4, false);
        assert_eq!(a, b, "same input and seed, same figures");

        let good = a
            .iter()
            .find(|f| f.grp == "good" && f.horizon == 252)
            .unwrap();
        assert_eq!(good.counts.population, 301);
        assert_eq!(good.counts.ended, 1);
        assert_eq!(good.counts.measured, 300);
        assert_eq!(good.ended_r63_n, 1);
        let m = good.median_m.unwrap();
        let r = good.m_range.unwrap();
        assert!(r.adj_lo <= r.lo && r.lo <= m && m <= r.hi && r.hi <= r.adj_hi);
        assert!(r.adjusted_excludes_zero(), "{r:?}");
        assert!((good.share_beat.unwrap() - 1.0).abs() < 1e-9);

        let plain = a
            .iter()
            .find(|f| f.grp == "plain" && f.horizon == 252)
            .unwrap();
        assert_eq!((plain.counts.too_recent, plain.counts.no_series), (1, 1));
        assert!(!plain.m_range.unwrap().adjusted_excludes_zero());

        let empty = a
            .iter()
            .find(|f| f.grp == "empty" && f.horizon == 252)
            .unwrap();
        assert_eq!(empty.counts.population, 0);
        assert!(empty.median_m.is_none() && empty.m_range.is_none());

        let c = a.iter().find(|f| f.kind == FigureKind::Contrast).unwrap();
        assert_eq!(c.grp, "good - plain");
        assert!((c.median_m.unwrap() - 0.10).abs() < 0.02);
        assert!(c.m_range.unwrap().adjusted_excludes_zero());
        assert_eq!(
            a.iter().filter(|f| f.kind == FigureKind::Contrast).count(),
            1,
            "contrasts at 252 only"
        );

        // Another seed moves the ranges a little, not the medians.
        let other = compute_figures(&groups, &contrasts, &cases, &y, 500, 7, 4, false);
        let g2 = other
            .iter()
            .find(|f| f.grp == "good" && f.horizon == 252)
            .unwrap();
        assert_eq!(g2.median_m, good.median_m);
    }

    #[test]
    fn small_groups_get_no_ranges_and_undeclared_groups_are_kept() {
        let y = flat_yardstick(&["2020-01"]);
        let cases: Vec<CaseInput> = (0..10)
            .map(|i| case(if i < 5 { "a" } else { "surprise" }, "2020-01", 0.1))
            .collect();
        let f = compute_figures(&["a"], &[], &cases, &y, 200, 1, 1, false);
        let a = f.iter().find(|x| x.grp == "a" && x.horizon == 252).unwrap();
        assert!(a.median_m.is_some() && a.m_range.is_none() && a.share_range.is_none());
        assert!(
            f.iter().any(|x| x.grp == "surprise"),
            "an undeclared group is reported"
        );
    }

    #[test]
    fn weighted_median_is_the_median_with_unit_weights() {
        let v = [1.0, 2.0, 3.0, 4.0];
        assert_eq!(weighted_median(&v, &[1, 1, 1, 1]), Some(2.5));
        assert_eq!(weighted_median(&v[..3], &[1, 1, 1]), Some(2.0));
        assert_eq!(weighted_median(&v, &[0, 0, 3, 1]), Some(3.0));
        assert_eq!(weighted_median(&v, &[1, 0, 0, 1]), Some(2.5));
        assert_eq!(weighted_median(&v, &[0, 0, 0, 0]), None);
    }

    fn months60() -> Vec<String> {
        (1..=60)
            .map(|i| format!("{}-{:02}", 2015 + (i - 1) / 12, (i - 1) % 12 + 1))
            .collect()
    }

    #[test]
    fn one_cluster_cannot_make_a_finding_under_method_2() {
        let months = months60();
        let mrefs: Vec<&str> = months.iter().map(|s| s.as_str()).collect();
        let y = flat_yardstick(&mrefs);
        let mut cases = Vec::new();
        for (i, m) in months.iter().enumerate() {
            for j in 0..5 {
                let noise = ((i * 7 + j * 13) % 11) as f64 / 100.0 - 0.05;
                // three of five cases a month are one company that did well
                let (x, cl) = if j < 3 {
                    (0.30 + noise, "A".to_string())
                } else {
                    (noise, format!("c{i}-{j}"))
                };
                let mut c = case("dom", m, x);
                c.cluster = Some(cl);
                cases.push(c);
            }
        }
        let one = compute_figures(&["dom"], &[], &cases, &y, 500, 3, 1, false);
        let two = compute_figures(&["dom"], &[], &cases, &y, 500, 3, 1, true);
        let f1 = one.iter().find(|f| f.horizon == 252).unwrap();
        let f2 = two.iter().find(|f| f.horizon == 252).unwrap();
        assert_eq!(f1.median_m, f2.median_m, "point figures do not change");
        assert!((f2.top_cluster_share.unwrap() - 0.6).abs() < 1e-9);
        assert_eq!(f2.clusters, 121);
        let (r1, r2) = (f1.m_range.unwrap(), f2.m_range.unwrap());
        assert!(r1.adjusted_excludes_zero(), "month bootstrap alone: {r1:?}");
        assert!(
            r2.adj_hi - r2.adj_lo > r1.adj_hi - r1.adj_lo,
            "the cluster draw widens the range: {r1:?} {r2:?}"
        );
        assert!(!f2.is_finding(true));
        assert!(f1.is_finding(false), "method@1 rule unchanged");
    }

    #[test]
    fn method_2_needs_ten_clusters_for_ranges() {
        let months = months60();
        let mrefs: Vec<&str> = months.iter().map(|s| s.as_str()).collect();
        let y = flat_yardstick(&mrefs);
        let cases: Vec<CaseInput> = months
            .iter()
            .enumerate()
            .map(|(i, m)| {
                let mut c = case("few", m, 0.1);
                c.cluster = Some(format!("k{}", i % 5));
                c
            })
            .collect();
        let one = compute_figures(&["few"], &[], &cases, &y, 200, 1, 1, false);
        let two = compute_figures(&["few"], &[], &cases, &y, 200, 1, 1, true);
        let at = |f: &[Figure]| f.iter().find(|f| f.horizon == 252).unwrap().m_range;
        assert!(at(&one).is_some());
        assert!(at(&two).is_none(), "5 clusters: too few to read");
        let f = two.iter().find(|f| f.horizon == 252).unwrap();
        assert_eq!((f.clusters, f.counts.measured), (5, 60));
    }

    #[test]
    fn two_way_draws_are_deterministic() {
        let months = months60();
        let mrefs: Vec<&str> = months.iter().map(|s| s.as_str()).collect();
        let y = flat_yardstick(&mrefs);
        let mut cases = Vec::new();
        for (i, m) in months.iter().enumerate() {
            for j in 0..4 {
                let noise = ((i * 5 + j * 3) % 13) as f64 / 100.0 - 0.06;
                for g in ["a", "b"] {
                    let mut c = case(g, m, noise + if g == "a" { 0.05 } else { 0.0 });
                    c.cluster = Some(format!("{g}{}", (i + j) % 40));
                    cases.push(c);
                }
            }
        }
        let run = || compute_figures(&["a", "b"], &[("a", "b")], &cases, &y, 300, 9, 3, true);
        assert_eq!(run(), run());
        let c = run()
            .into_iter()
            .find(|f| f.kind == FigureKind::Contrast)
            .unwrap();
        assert!(c.m_range.is_some() && c.clusters == 40);
    }
}
