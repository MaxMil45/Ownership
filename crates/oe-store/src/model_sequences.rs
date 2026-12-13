//! Filing sequences for `research.sequence_transformer@1`
//! (`research/specs/sequence_transformer.v1.md`).
//!
//! For each case (issuer + day) the issuer's filing events with `known_on <= day`,
//! the 64 most recent within 730 days, as small integer tokens. Pure SEC tables,
//! each event read as first reported and by its own `known_on`. No names, no text.

use crate::db::StoreError;
use crate::model_distress::day_num;
use postgres::Client;
use std::collections::HashMap;

/// Most recent events kept per case.
pub const MAX_TOKENS: usize = 64;
/// Look-back in days.
pub const MAX_AGE_DAYS: i32 = 730;

/// The kinds of the spec's token table.
pub const KIND_BUY: u8 = 1;
pub const KIND_SELL: u8 = 2;
pub const KIND_EIGHT_K: u8 = 3;
pub const KIND_NT: u8 = 4;
pub const KIND_CONTEST: u8 = 5;
pub const KIND_13D: u8 = 6;
pub const KIND_144: u8 = 7;
pub const KIND_408: u8 = 8;

/// Items of the 8-K bitmask (bit 15 = any other item).
pub const EIGHT_K_ITEMS: [&str; 15] = [
    "1.01", "1.02", "1.03", "2.02", "2.03", "2.05", "3.01", "3.02", "4.01", "4.02", "5.02", "5.07",
    "7.01", "8.01", "9.01",
];

/// Which of the two targets a sequence is built for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeqTarget {
    NextBuyer,
    SaleFollowsNotice,
}

impl SeqTarget {
    /// Form 144 and Item 408 tokens only for the notice target (spec).
    fn notices(self) -> bool {
        self == Self::SaleFollowsNotice
    }
}

/// One case: its reference, issuer and day (`YYYY-MM-DD`).
#[derive(Debug, Clone)]
pub struct SeqCase {
    pub case_ref: String,
    pub issuer_cik: i64,
    pub known_on: String,
}

/// One token. `age` is in days before the case day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeqToken {
    pub kind: u8,
    pub role: u8,
    pub vbin: u8,
    pub flag: u8,
    pub sub: u16,
    pub age: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Event {
    day: i32,
    kind: u8,
    sub: u16,
    role: u8,
    vbin: u8,
    flag: u8,
}

/// The Item 4 group code of the spec (0 none, 1 engagement, 2 deal_or_placement,
/// 3 insider_or_controller, 4 investment_only).
pub fn item4_code(group: &str) -> u16 {
    match group {
        "engagement" => 1,
        "deal_or_placement" => 2,
        "insider_or_controller" => 3,
        "investment_only" => 4,
        _ => 0,
    }
}

/// Half-decade value bins: 1..=6 for < 1e3, < 1e4, < 1e5, < 1e6, < 1e7, >= 1e7; 0 unknown.
pub fn value_bin(value_usd: f64) -> u8 {
    if !value_usd.is_finite() || value_usd <= 0.0 {
        return 0;
    }
    let edges = [1e3, 1e4, 1e5, 1e6, 1e7];
    1 + edges.iter().filter(|&&e| value_usd >= e).count() as u8
}

/// The role bucket of a Form 144 relationships list (`2` officer, `3` director,
/// `4` 10% owner, `5` other).
pub fn notice_role(relationships: &[String]) -> u8 {
    let has = |needle: &str| {
        relationships
            .iter()
            .any(|r| r.to_ascii_lowercase().contains(needle))
    };
    if has("officer") {
        2
    } else if has("director") {
        3
    } else if has("10%") || has("ten percent") {
        4
    } else {
        5
    }
}

fn eight_k_mask(items: &[String]) -> u16 {
    let mut mask = 0u16;
    for item in items {
        match EIGHT_K_ITEMS.iter().position(|i| *i == item.trim()) {
            Some(bit) => mask |= 1 << bit,
            None => mask |= 1 << 15,
        }
    }
    mask
}

/// Builds one sequence per case, in the order of `cases`.
///
/// `last_day` is the newest case day (events after it are never read).
pub fn build_sequences(
    client: &mut Client,
    target: SeqTarget,
    cases: &[SeqCase],
) -> Result<Vec<Vec<SeqToken>>, StoreError> {
    let Some(last_day) = cases.iter().map(|c| c.known_on.as_str()).max() else {
        return Ok(Vec::new());
    };
    let mut ciks: Vec<i64> = cases.iter().map(|c| c.issuer_cik).collect();
    ciks.sort_unstable();
    ciks.dedup();

    let mut events: HashMap<i64, Vec<Event>> = HashMap::new();
    let mut push = |cik: i64, e: Event| events.entry(cik).or_default().push(e);

    // Form 4 open-market buys and sales, as first reported (the Round 2 selection).
    for r in client.query(
        "WITH raw_tx AS (
            SELECT t.issuer_cik, t.owner_cik, t.transaction_date, t.code, t.accession, f.accepted_at,
                   (f.accepted_at AT TIME ZONE 'America/New_York')::date AS acc_day,
                   min((f.accepted_at AT TIME ZONE 'America/New_York')::date)
                     OVER (PARTITION BY t.issuer_cik, t.owner_cik, t.transaction_date, t.code) AS first_day,
                   t.shares, t.price_per_share, t.plan_10b5_1
            FROM insider_transaction t
            JOIN filing f ON f.accession = t.accession
            WHERE NOT t.is_derivative
              AND t.issuer_cik = ANY($1)
              AND t.code IN ('P', 'S')
              AND ((t.code = 'P' AND t.acquired_disposed IS DISTINCT FROM 'D')
                OR (t.code = 'S' AND t.acquired_disposed = 'D'))
              AND t.transaction_date <= (f.accepted_at AT TIME ZONE 'America/New_York')::date
              AND t.transaction_date >= (f.accepted_at AT TIME ZONE 'America/New_York')::date - 365
              AND (f.accepted_at AT TIME ZONE 'America/New_York')::date >= DATE '2012-01-01'
              AND (f.accepted_at AT TIME ZONE 'America/New_York')::date <= $2::text::date
         ),
         agg AS (
            SELECT issuer_cik, owner_cik, transaction_date, code, first_day,
                   (array_agg(accession ORDER BY accepted_at, accession))[1] AS first_acc,
                   COALESCE(sum(shares * price_per_share) FILTER (
                       WHERE acc_day = first_day AND price_per_share > 0
                         AND price_per_share <= 2000000 AND shares * price_per_share <= 2000000000
                   ), 0)::float8 AS value_usd,
                   bool_or(COALESCE(plan_10b5_1, false)) FILTER (WHERE acc_day = first_day) AS is_10b5_1
            FROM raw_tx
            GROUP BY issuer_cik, owner_cik, transaction_date, code, first_day
         )
         SELECT a.issuer_cik, a.first_day - DATE '1970-01-01', a.code = 'P', a.value_usd,
                COALESCE(r.officer_title ~* '(CHIEF EXECUTIVE|(^|[^A-Z])CEO([^A-Z]|$)|CHIEF FINANCIAL|(^|[^A-Z])CFO([^A-Z]|$))', false),
                COALESCE(r.is_officer, false), COALESCE(r.is_director, false),
                COALESCE(r.is_ten_percent_owner, false), COALESCE(a.is_10b5_1, false)
         FROM agg a
         LEFT JOIN LATERAL (
            SELECT officer_title, is_officer, is_director, is_ten_percent_owner
            FROM filing_owner_role r
            WHERE r.accession = a.first_acc AND r.owner_cik = a.owner_cik
            ORDER BY r.position LIMIT 1
         ) r ON true",
        &[&ciks, &last_day],
    )? {
        let (ceo_cfo, officer, director, ten): (bool, bool, bool, bool) =
            (r.get(4), r.get(5), r.get(6), r.get(7));
        let role = if ceo_cfo {
            1
        } else if officer {
            2
        } else if director {
            3
        } else if ten {
            4
        } else {
            5
        };
        let is_buy: bool = r.get(2);
        push(
            r.get(0),
            Event {
                day: r.get(1),
                kind: if is_buy { KIND_BUY } else { KIND_SELL },
                sub: 0,
                role,
                vbin: value_bin(r.get(3)),
                flag: u8::from(r.get::<_, bool>(8)),
            },
        );
    }

    // 8-K filings, one token per accession, items as a bitmask.
    for r in client.query(
        "SELECT issuer_cik, accession, known_on - DATE '1970-01-01', array_agg(item)
         FROM issuer_filing_item
         WHERE form IN ('8-K', '8-K/A') AND issuer_cik = ANY($1) AND known_on <= $2::text::date
         GROUP BY issuer_cik, accession, known_on",
        &[&ciks, &last_day],
    )? {
        let items: Vec<String> = r.get(3);
        push(
            r.get(0),
            Event {
                day: r.get(2),
                kind: KIND_EIGHT_K,
                sub: eight_k_mask(&items),
                role: 0,
                vbin: 0,
                flag: 0,
            },
        );
    }

    // NT late-filing notices, one token per accession.
    for r in client.query(
        "SELECT DISTINCT issuer_cik, accession, known_on - DATE '1970-01-01'
         FROM issuer_filing_item
         WHERE form LIKE 'NT %' AND issuer_cik = ANY($1) AND known_on <= $2::text::date",
        &[&ciks, &last_day],
    )? {
        push(
            r.get(0),
            Event {
                day: r.get(2),
                kind: KIND_NT,
                sub: 0,
                role: 0,
                vbin: 0,
                flag: 0,
            },
        );
    }

    // Proxy-contest filings by subject company.
    for r in client.query(
        "SELECT c.subject_cik, ((f.accepted_at AT TIME ZONE 'America/New_York')::date - DATE '1970-01-01')
         FROM contest_filing c JOIN filing f ON f.accession = c.accession
         WHERE c.subject_cik = ANY($1)
           AND (f.accepted_at AT TIME ZONE 'America/New_York')::date <= $2::text::date",
        &[&ciks, &last_day],
    )? {
        push(
            r.get(0),
            Event {
                day: r.get(1),
                kind: KIND_CONTEST,
                sub: 0,
                role: 0,
                vbin: 0,
                flag: 0,
            },
        );
    }

    // Schedule 13D originals: the text history (2015 to 2024-12) and the structured
    // filings (2024-12-23 on), once per accession. The Item 4 group is the registered
    // `activist.new_13d_by_intent@1` rule on the Item 4 text in both.
    for r in client.query(
        "SELECT subject_cik, known_on - DATE '1970-01-01', COALESCE(item4_group, 'no_text')
         FROM schedule13_text_filing
         WHERE status = 'ok' AND extractor = 'R2@research.sc13d_history.v2'
           AND subject_cik = ANY($1) AND known_on <= $2::text::date",
        &[&ciks, &last_day],
    )? {
        let group: String = r.get(2);
        push(
            r.get::<_, i64>(0),
            Event {
                day: r.get(1),
                kind: KIND_13D,
                sub: item4_code(&group),
                role: 0,
                vbin: 0,
                flag: 0,
            },
        );
    }
    for r in client.query(
        "SELECT s.issuer_cik, ((f.accepted_at AT TIME ZONE 'America/New_York')::date - DATE '1970-01-01'),
                s.purpose_of_transaction
         FROM schedule13_filing s JOIN filing f ON f.accession = s.accession
         WHERE s.schedule = 'D' AND s.submission_type = 'SCHEDULE 13D'
           AND s.issuer_cik = ANY($1)
           AND (f.accepted_at AT TIME ZONE 'America/New_York')::date <= $2::text::date",
        &[&ciks, &last_day],
    )? {
        let text: Option<String> = r.get(2);
        let group = oe_sched13::extract::intent_group(text.as_deref());
        push(
            r.get(0),
            Event {
                day: r.get(1),
                kind: KIND_13D,
                sub: item4_code(group),
                role: 0,
                vbin: 0,
                flag: 0,
            },
        );
    }

    if target.notices() {
        for r in client.query(
            "SELECT n.issuer_cik, ((f.accepted_at AT TIME ZONE 'America/New_York')::date - DATE '1970-01-01'),
                    n.relationships
             FROM form144_notice n JOIN filing f ON f.accession = n.accession
             WHERE n.issuer_cik = ANY($1)
               AND (f.accepted_at AT TIME ZONE 'America/New_York')::date <= $2::text::date",
            &[&ciks, &last_day],
        )? {
            let relationships: Vec<String> = r.get(2);
            push(
                r.get(0),
                Event {
                    day: r.get(1),
                    kind: KIND_144,
                    sub: 0,
                    role: notice_role(&relationships),
                    vbin: 0,
                    flag: 0,
                },
            );
        }
        for r in client.query(
            "SELECT a.registrant_cik, ((f.accepted_at AT TIME ZONE 'America/New_York')::date - DATE '1970-01-01'),
                    bool_or(a.rule_10b5_1_adopted OR a.non_rule_adopted),
                    bool_or(a.rule_10b5_1_terminated OR a.non_rule_terminated)
             FROM trading_arrangement a JOIN filing f ON f.accession = a.accession
             WHERE a.registrant_cik = ANY($1)
               AND (f.accepted_at AT TIME ZONE 'America/New_York')::date <= $2::text::date
             GROUP BY a.registrant_cik, a.accession, f.accepted_at",
            &[&ciks, &last_day],
        )? {
            let (adopted, terminated): (bool, bool) = (r.get(2), r.get(3));
            let sub = u16::from(adopted) | (u16::from(terminated) << 1);
            if sub == 0 {
                continue;
            }
            push(
                r.get(0),
                Event {
                    day: r.get(1),
                    kind: KIND_408,
                    sub,
                    role: 0,
                    vbin: 0,
                    flag: 0,
                },
            );
        }
    }

    for v in events.values_mut() {
        v.sort_unstable();
    }

    let mut out = Vec::with_capacity(cases.len());
    for case in cases {
        let day = day_num(&case.known_on).ok_or_else(|| {
            StoreError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("case {}: bad known_on {:?}", case.case_ref, case.known_on),
            ))
        })?;
        out.push(
            events
                .get(&case.issuer_cik)
                .map_or_else(Vec::new, |v| tokens_for(v, day)),
        );
    }
    Ok(out)
}

/// The tokens of one case from the issuer's sorted events: `day - 730 <= event day <= day`,
/// the 64 newest, oldest first.
fn tokens_for(sorted: &[Event], day: i32) -> Vec<SeqToken> {
    let end = sorted.partition_point(|e| e.day <= day);
    let begin = sorted.partition_point(|e| e.day < day - MAX_AGE_DAYS);
    let begin = begin.max(end.saturating_sub(MAX_TOKENS));
    sorted[begin..end]
        .iter()
        .map(|e| SeqToken {
            kind: e.kind,
            role: e.role,
            vbin: e.vbin,
            flag: e.flag,
            sub: e.sub,
            age: u16::try_from(day - e.day).unwrap_or(u16::MAX),
        })
        .collect()
}

/// Bytes per token in the binary file.
pub const RECORD_BYTES: usize = 8;

/// The binary form: `MAX_TOKENS` records per case, oldest first, left aligned,
/// padded with zero records (`kind = 0`). Record = kind, role, vbin, flag (one byte
/// each), then `sub` and `age` as little-endian `u16`.
pub fn encode(sequences: &[Vec<SeqToken>]) -> Vec<u8> {
    let mut out = vec![0u8; sequences.len() * MAX_TOKENS * RECORD_BYTES];
    for (i, seq) in sequences.iter().enumerate() {
        for (j, t) in seq.iter().take(MAX_TOKENS).enumerate() {
            let at = (i * MAX_TOKENS + j) * RECORD_BYTES;
            out[at] = t.kind;
            out[at + 1] = t.role;
            out[at + 2] = t.vbin;
            out[at + 3] = t.flag;
            out[at + 4..at + 6].copy_from_slice(&t.sub.to_le_bytes());
            out[at + 6..at + 8].copy_from_slice(&t.age.to_le_bytes());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(day: i32, kind: u8) -> Event {
        Event {
            day,
            kind,
            sub: 0,
            role: 0,
            vbin: 0,
            flag: 0,
        }
    }

    #[test]
    fn value_bins_are_half_decades() {
        assert_eq!(value_bin(0.0), 0);
        assert_eq!(value_bin(f64::NAN), 0);
        assert_eq!(value_bin(999.0), 1);
        assert_eq!(value_bin(1000.0), 2);
        assert_eq!(value_bin(99_999.0), 3);
        assert_eq!(value_bin(10_000_000.0), 6);
        assert_eq!(value_bin(5e9), 6);
    }

    #[test]
    fn eight_k_items_become_a_bitmask_with_an_other_bit() {
        let m = eight_k_mask(&["2.02".into(), "9.01".into()]);
        assert_eq!(m, (1 << 3) | (1 << 14));
        assert_eq!(eight_k_mask(&["6.99".into()]), 1 << 15);
        assert_eq!(eight_k_mask(&[]), 0);
    }

    #[test]
    fn notice_roles_follow_the_relationships() {
        assert_eq!(notice_role(&["Officer".into(), "Director".into()]), 2);
        assert_eq!(notice_role(&["Director".into()]), 3);
        assert_eq!(notice_role(&["10% Stockholder".into()]), 4);
        assert_eq!(notice_role(&[]), 5);
    }

    #[test]
    fn a_case_sees_only_events_up_to_its_day_and_the_newest_64() {
        let mut v: Vec<Event> = (0..100).map(|d| ev(1000 + d, 1)).collect();
        v.push(ev(5000, 2));
        v.sort_unstable();
        // Day 1099: events 1000..=1099 qualify, the 64 newest are 1036..=1099.
        let t = tokens_for(&v, 1099);
        assert_eq!(t.len(), MAX_TOKENS);
        assert_eq!(t.first().unwrap().age, 63);
        assert_eq!(t.last().unwrap().age, 0);
        assert!(t.iter().all(|x| x.kind == 1));
        // An event on a later day is never seen.
        assert!(tokens_for(&v, 4999).iter().all(|x| x.kind == 1));
        // Older than 730 days is dropped.
        assert!(tokens_for(&v, 1099 + 731 + 100).is_empty());
        assert_eq!(tokens_for(&v, 1099 + MAX_AGE_DAYS).len(), 1);
    }

    #[test]
    fn the_binary_form_is_fixed_width_and_padded() {
        let seq = vec![vec![SeqToken {
            kind: 3,
            role: 0,
            vbin: 0,
            flag: 0,
            sub: 0x0108,
            age: 700,
        }]];
        let bytes = encode(&seq);
        assert_eq!(bytes.len(), MAX_TOKENS * RECORD_BYTES);
        assert_eq!(&bytes[..8], &[3, 0, 0, 0, 0x08, 0x01, 0xBC, 0x02]);
        assert!(bytes[8..].iter().all(|&b| b == 0));
    }

    #[test]
    fn item4_codes_follow_the_spec() {
        assert_eq!(item4_code("engagement"), 1);
        assert_eq!(item4_code("investment_only"), 4);
        assert_eq!(item4_code("no_text"), 0);
    }
}
