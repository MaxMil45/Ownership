//! The Recommendations view of the Strategy Lab (`lab/method.v1.md` section 6):
//! one list across companies from the current picks of frozen strategies, each
//! row with the evidence for and against it. Local and personal (ADR 0018).

use crate::db::check_schema;
use crate::lab::{families_of, forward_summary, frozen_strategies, price_end, LabError};
use crate::prices::outcome_summary;
use crate::study_read::latest_run as study_run;
use oe_core::date::Date;
use oe_lab::{Strategy, Tier};
use postgres::Client;
use std::collections::BTreeMap;
use std::fmt::Write as _;

pub const SENTENCE: &str =
    "Based on past filings and your price file. It does not know your finances, taxes or other holdings.";
/// Prices older than this many days grey the list out.
pub const STALE_AFTER_DAYS: i32 = 10;
pub const MAX_ROWS: usize = 25;
/// Today's picks are signals known in the last this many days.
pub const CANDIDATE_LAG_DAYS: i32 = 10;

#[derive(Debug, Clone)]
pub struct PickBy {
    pub strategy: String,
    pub hash: String,
    pub tier: Tier,
    pub family: String,
    pub known_on: String,
    pub receipt: String,
    pub rank_value: f64,
    pub last_close: f64,
    pub change_since_entry: Option<f64>,
    /// Lower, mean, and upper end of the excess vs placebo (holdout if looked at, else development).
    pub excess_lo: Option<f64>,
    pub excess_mean: Option<f64>,
    pub excess_hi: Option<f64>,
    pub deflated_sharpe: Option<f64>,
    pub from_holdout: bool,
    pub forward: Option<String>,
    /// Frozen (paper trading) rather than only backtested.
    pub frozen: bool,
    /// Size band at signal time (`method.v1.md` §6 small-cap flag).
    pub small_band: bool,
    /// Strategy's unpriceable share (`method.v1.md` §6 >20% flag).
    pub unpriceable_share: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct Flag {
    /// `serious`, `warn` or `info`.
    pub severity: &'static str,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct Recommendation {
    pub issuer_cik: i64,
    pub name: Option<String>,
    pub ticker: Option<String>,
    pub picks: Vec<PickBy>,
    pub best_tier: Tier,
    pub evidence: Vec<String>,
    pub against: Vec<Flag>,
    pub serious: bool,
}

#[derive(Debug, Clone)]
pub struct Recommendations {
    pub as_of: String,
    pub price_end: String,
    pub price_age_days: i32,
    pub stale: bool,
    pub heading: String,
    pub sentence: &'static str,
    pub frozen_strategies: usize,
    pub trials: i64,
    pub holdout_looks: i64,
    pub rows: Vec<Recommendation>,
    pub caveats: Vec<String>,
}

fn tier_rank(t: Tier) -> i32 {
    match t {
        Tier::T3 => 3,
        Tier::T2 => 2,
        Tier::T1 => 1,
        _ => 0,
    }
}

fn pct(x: f64) -> String {
    let t = format!("{:.1}", x * 100.0);
    if t == "0.0" || t == "-0.0" {
        "0.0%".into()
    } else if x > 0.0 {
        format!("+{t}%")
    } else {
        format!("{t}%")
    }
}

fn money(x: f64) -> String {
    if x >= 1e6 {
        format!("${:.1}M", x / 1e6)
    } else {
        format!("${:.0}k", x / 1e3)
    }
}

/// The study that matches a signal family, if any.
fn study_for(family: &str) -> Option<&'static str> {
    Some(match family {
        "insider.buy" => "insider.buy_by_role@4",
        "insider.cluster_buy" => "insider.cluster_buy_by_buyers@4",
        "insider.planned_sale" => "insider.planned_sale_first_vs_routine@4",
        "insider.plan_terminated" => "insider.plan_ended_cooling_off@4",
        "activist.new_13d" => "activist.new_13d_by_intent@3",
        "fund.new_position" => "fund.new_position_by_manager@3",
        "official.buy" | "official.sale" => "official.trade_by_committee@3",
        _ => return None,
    })
}

/// "What the gathered evidence says" about a family: History's twelve-month
/// figure against SPY and the baseline of an ordinary month, and the latest
/// matching study's count of robust findings. Shown even when it disagrees
/// with the strategy.
fn family_evidence(
    client: &mut Client,
    family: &str,
    summary: &[crate::prices::OutcomeSummary],
) -> Vec<String> {
    let mut out = Vec::new();
    let h252 =
        |s: &crate::prices::OutcomeSummary| s.horizons.iter().find(|h| h.days == 252).cloned();
    let fam_key = family;
    let base = summary
        .iter()
        .find(|s| s.family == "baseline.any_month")
        .and_then(h252);
    if let Some(s) = summary.iter().find(|s| s.family == fam_key) {
        if let Some(h) = h252(s) {
            let mut line = format!(
                "History, 12 months after the filing became public: {} cases, median {} against SPY, {} beat it",
                h.n,
                h.median_excess.map(pct).unwrap_or_else(|| "–".into()),
                h.share_beat.map(|x| format!("{:.0}%", x * 100.0)).unwrap_or_else(|| "–".into()),
            );
            if let Some(b) = base {
                line.push_str(&format!(
                    "; an ordinary company in an ordinary month: median {}, {} beat it",
                    b.median_excess.map(pct).unwrap_or_else(|| "–".into()),
                    b.share_beat
                        .map(|x| format!("{:.0}%", x * 100.0))
                        .unwrap_or_else(|| "–".into()),
                ));
            }
            line.push_str(" (survivors only: delisted companies are missing from the price file)");
            out.push(line);
        }
    }
    if let Some(study) = study_for(family) {
        if let Ok(Some(run)) = study_run(client, study) {
            let groups: Vec<_> = run
                .figures
                .iter()
                .filter(|f| f.scenario.is_none() && f.horizon == 252)
                .collect();
            let findings = groups.iter().filter(|f| f.is_finding(true)).count();
            out.push(format!(
                "Study {study}: {findings} of {} comparisons at 12 months were robust findings (an adjusted range that leaves out zero, with no company holding over 20% of the cases)",
                groups.len()
            ));
        }
    }
    out
}

/// The evidence against one company, point in time at `as_of`.
fn against(client: &mut Client, cik: i64, as_of: Date) -> Result<Vec<Flag>, LabError> {
    let mut flags = Vec::new();
    let from = as_of.add_days(-180).to_string();
    let to = as_of.to_string();
    // Insider sales and planned sales in the last 180 days.
    for r in client.query(
        "SELECT family, count(*), coalesce(sum((attrs->>'value_usd')::float8), 0),
                count(*) FILTER (WHERE (attrs->>'is_first') = '1')
         FROM lab_signal
         WHERE issuer_cik = $1 AND known_on > $2::text::date AND known_on <= $3::text::date
           AND family IN ('insider.sale', 'insider.planned_sale', 'insider.plan_terminated')
         GROUP BY family",
        &[&cik, &from, &to],
    )? {
        let family: String = r.get(0);
        let n: i64 = r.get(1);
        let value: f64 = r.get(2);
        let first: i64 = r.get(3);
        let text = match family.as_str() {
            "insider.sale" => format!(
                "{n} insider sale(s) in the last 180 days, {} in all",
                money(value)
            ),
            "insider.planned_sale" => format!(
                "{n} Form 144 planned sale notice(s) in the last 180 days, {} in all{}",
                money(value),
                if first > 0 {
                    format!(", {first} the seller's first in a year")
                } else {
                    String::new()
                }
            ),
            _ => format!("{n} insider 10b5-1 plan termination(s) in the last 180 days"),
        };
        flags.push(Flag {
            severity: "warn",
            text,
        });
    }
    // Delisting and bankruptcy filings, ever, up to as_of.
    for r in client.query(
        "SELECT form, item, known_on::text, accession FROM delisting
         WHERE issuer_cik = $1 AND known_on <= $2::text::date ORDER BY known_on DESC LIMIT 4",
        &[&cik, &to],
    )? {
        let form: String = r.get(0);
        let item: String = r.get(1);
        let day: String = r.get(2);
        let what = if form.starts_with("8-K") && item == "1.03" {
            "bankruptcy or receivership (8-K Item 1.03)".to_string()
        } else if form.starts_with("8-K") {
            "notice of delisting or failure to meet a listing rule (8-K Item 3.01)".to_string()
        } else {
            format!("Form {form}: the company asked to be delisted or deregistered")
        };
        flags.push(Flag {
            severity: "serious",
            text: format!("{what}, filed {day} (accession {})", r.get::<_, String>(3)),
        });
    }
    // Funds that closed their position (13F), last 180 days.
    let exits: i64 = client
        .query_one(
            "SELECT count(*) FROM event_feed
             WHERE issuer_cik = $1 AND rule_id LIKE 'fund.exit@%'
               AND known_on > $2::text::date AND known_on <= $3::text::date",
            &[&cik, &from, &to],
        )?
        .get(0);
    if exits > 0 {
        flags.push(Flag {
            severity: "warn",
            text: format!(
                "{exits} fund(s) closed their whole position in the last quarter reported"
            ),
        });
    }
    // Schedule 13D/G filers reporting under 5% in the last 180 days (by SEC
    // acceptance date in US Eastern, never event_date, to stay point-in-time).
    let under5: i64 = client
        .query_one(
            "SELECT count(DISTINCT p.name) FROM schedule13_filing f
             JOIN filing fl USING (accession)
             JOIN schedule13_person p USING (accession)
             WHERE f.issuer_cik = $1 AND p.percent_of_class < 5
               AND (fl.accepted_at AT TIME ZONE 'America/New_York')::date > $2::text::date
               AND (fl.accepted_at AT TIME ZONE 'America/New_York')::date <= $3::text::date",
            &[&cik, &from, &to],
        )?
        .get(0);
    if under5 > 0 {
        flags.push(Flag {
            severity: "warn",
            text: format!("{under5} Schedule 13D/G filer(s) reported holding under 5% (an exit) in the last 180 days"),
        });
    }
    // Price data.
    let status: Option<String> = client
        .query_opt(
            "SELECT status FROM issuer_price_series WHERE issuer_cik = $1",
            &[&cik],
        )?
        .map(|r| r.get(0));
    match status.as_deref() {
        Some("ok") | Some("ok_adjusted") => {}
        Some(s) => flags.push(Flag {
            severity: "warn",
            text: format!(
                "its price series did not pass the check against insiders' reported prices ({s})"
            ),
        }),
        None => flags.push(Flag {
            severity: "warn",
            text: "no price series in your price file".into(),
        }),
    }
    Ok(flags)
}

/// Which strategies feed the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Frozen strategies only (the method's recommendations list).
    Frozen,
    /// Every strategy with a development backtest that is not retired: today's
    /// picks of each, with its evidence, frozen or not.
    Tested,
}

/// The recommendations at `as_of` (default: the last price day).
pub fn recommendations(
    client: &mut Client,
    as_of: Option<Date>,
    today: Date,
) -> Result<Recommendations, LabError> {
    recommendations_in(client, as_of, today, Scope::Frozen)
}

/// The list at `as_of` from the strategies `scope` names.
pub fn recommendations_in(
    client: &mut Client,
    as_of: Option<Date>,
    today: Date,
    scope: Scope,
) -> Result<Recommendations, LabError> {
    check_schema(client)?;
    let end = price_end(client)?
        .ok_or_else(|| LabError::Refused("no prices: run `oe prices-import` first".into()))?;
    let as_of = as_of.unwrap_or(end);
    let age = end.days_until(today);
    let stale = age > STALE_AFTER_DAYS;
    let overviews = crate::lab::list_strategy_overviews(client)?;
    let frozen_set: std::collections::HashSet<String> = frozen_strategies(client)?
        .into_iter()
        .map(|f| f.strategy_hash)
        .collect();
    let selected_overviews: Vec<_> = overviews
        .into_iter()
        .filter(|ov| match scope {
            Scope::Frozen => frozen_set.contains(&ov.row.hash),
            Scope::Tested => ov.row.dev_runs > 0,
        })
        .collect();
    let mut any_edge = false;
    let trials = crate::lab::trial_count(client)?;
    let (looks, _) = crate::lab::holdout_looks(client, "")?;
    let summary = outcome_summary(client).map_err(LabError::Store)?;

    let mut by_issuer: BTreeMap<i64, Vec<PickBy>> = BTreeMap::new();
    let mut families: Vec<String> = Vec::new();
    let mut considered = 0usize;
    for ov in &selected_overviews {
        let hash = &ov.row.hash;
        let st = Strategy::from_json(&ov.row.json).map_err(|e| LabError::Refused(e.to_string()))?;
        let tier = crate::lab::tier_from_overview(client, ov)?;
        if tier_rank(tier) == 0 {
            continue; // retired or untested: never feeds the list
        }
        considered += 1;
        let inputs = crate::lab::load_candidate_inputs(
            client,
            &families_of(&st),
            as_of.add_days(-CANDIDATE_LAG_DAYS),
            as_of,
        )?;
        let (picks, _) = oe_lab::candidates(&inputs, &st, as_of, CANDIDATE_LAG_DAYS);
        let (run_sum, from_holdout) = match (&ov.holdout, &ov.dev) {
            (Some(h), _) => (Some(h), true),
            (None, Some(d)) => (Some(d), false),
            _ => (None, false),
        };
        let ev = run_sum.and_then(crate::lab::DevRunSummary::to_evidence);
        let excess_hi = run_sum.and_then(|s| s.excess_hi);
        if ev.is_some_and(|e| e.excess_placebo_lo > 0.0) {
            any_edge = true;
        }
        let is_frozen = frozen_set.contains(hash);
        let forward = if is_frozen {
            forward_summary(client, hash)?.map(|(fw, _)| {
                format!(
                    "{:.0} months of forward paper trading, {} closed positions, excess vs placebo {} [{}, …]",
                    fw.months,
                    fw.closed_positions,
                    pct(fw.excess_placebo_mean),
                    pct(fw.excess_placebo_lo)
                )
            })
        } else {
            None
        };
        if !families.contains(&st.family) {
            families.push(st.family.clone());
        }
        let refs: Vec<String> = picks.iter().map(|c| c.reference.clone()).collect();
        let receipts = crate::lab::signal_receipts(client, &st.family, &refs)?;
        for c in picks {
            let receipt = receipts
                .get(&c.reference)
                .cloned()
                .unwrap_or_else(|| c.reference.clone());
            by_issuer.entry(c.issuer_cik).or_default().push(PickBy {
                strategy: st.name.clone(),
                hash: hash.clone(),
                tier,
                family: st.family.clone(),
                known_on: c.known_on.to_string(),
                receipt,
                rank_value: c.rank_value,
                last_close: c.last_close,
                change_since_entry: c.change_since_entry,
                excess_lo: ev.map(|e| e.excess_placebo_lo),
                excess_mean: ev.map(|e| e.excess_placebo_mean),
                excess_hi,
                deflated_sharpe: ev.map(|e| e.deflated_sharpe),
                from_holdout,
                forward: forward.clone(),
                frozen: is_frozen,
                small_band: c.band == oe_lab::data::SizeBand::Small,
                unpriceable_share: ev.map(|e| e.unpriceable_share),
            });
        }
    }

    let mut evidence_cache: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for fam in &families {
        let lines = family_evidence(client, fam, &summary);
        evidence_cache.insert(fam.clone(), lines);
    }

    let mut rows = Vec::new();
    for (cik, picks) in by_issuer {
        let best_tier = picks
            .iter()
            .map(|p| p.tier)
            .max_by_key(|t| tier_rank(*t))
            .unwrap_or(Tier::T1);
        let mut evidence: Vec<String> = Vec::new();
        for p in &picks {
            for l in evidence_cache.get(&p.family).into_iter().flatten() {
                if !evidence.contains(l) {
                    evidence.push(l.clone());
                }
            }
        }
        let mut flags = against(client, cik, as_of)?;
        // Method §6 required flags: small size band & unpriceable share > 20%.
        if picks.iter().any(|p| p.small_band) {
            flags.push(Flag {
                severity: "info",
                text: "small size band (higher trading costs and volatility)".into(),
            });
        }
        let worst_unpriceable = picks
            .iter()
            .filter_map(|p| p.unpriceable_share)
            .fold(0.0_f64, f64::max);
        if worst_unpriceable > 0.20 {
            flags.push(Flag {
                severity: "warn",
                text: format!(
                    "{:.0}% of this strategy's historical signals had no usable price series (above the 20% caution bar)",
                    worst_unpriceable * 100.0
                ),
            });
        }
        let name_row = client.query_opt(
            "SELECT name, ticker FROM issuer_directory WHERE cik = $1",
            &[&cik],
        )?;
        let (name, ticker) = match name_row {
            Some(r) => (Some(r.get::<_, String>(0)), r.get::<_, Option<String>>(1)),
            None => {
                let fallback = client.query_opt(
                    "SELECT issuer_name, ticker
                     FROM (SELECT issuer_name, ticker, accession FROM ownership_issuer
                           WHERE issuer_cik = $1 OFFSET 0) o
                     ORDER BY accession DESC LIMIT 1",
                    &[&cik],
                )?;
                match fallback {
                    Some(r) => (Some(r.get::<_, String>(0)), r.get::<_, Option<String>>(1)),
                    None => (None, None),
                }
            }
        };
        let serious = flags.iter().any(|f| f.severity == "serious");
        rows.push(Recommendation {
            issuer_cik: cik,
            name,
            ticker,
            picks,
            best_tier,
            evidence,
            against: flags,
            serious,
        });
    }
    // Ranking (method section 6): best tier, then the lower end of the range
    // (never the point estimate), then independent strategies, then fewer flags.
    let key = |r: &Recommendation| {
        let lo = r
            .picks
            .iter()
            .filter(|p| p.tier == r.best_tier)
            .filter_map(|p| p.excess_lo)
            .fold(f64::NEG_INFINITY, f64::max);
        let newest = r
            .picks
            .iter()
            .map(|p| p.known_on.clone())
            .max()
            .unwrap_or_default();
        (
            tier_rank(r.best_tier),
            lo,
            r.picks.len(),
            -(r.against.len() as i64),
            newest,
        )
    };
    rows.sort_by(|a, b| {
        a.serious.cmp(&b.serious).then_with(|| {
            let (ka, kb) = (key(a), key(b));
            kb.0.cmp(&ka.0)
                .then(kb.1.partial_cmp(&ka.1).unwrap_or(std::cmp::Ordering::Equal))
                .then(kb.2.cmp(&ka.2))
                .then(kb.3.cmp(&ka.3))
                .then(kb.4.cmp(&ka.4))
        })
    });
    rows.truncate(MAX_ROWS);

    let any_t2 = rows.iter().any(|r| tier_rank(r.best_tier) >= 2);
    let heading = if scope == Scope::Tested && considered == 0 {
        "No strategy has been backtested yet: run `oe lab backtest <name>` first.".to_string()
    } else if scope == Scope::Tested && !any_edge {
        "Today's picks of every tested strategy. None of these strategies beat random companies of the same size in testing, so treat each pick as an idea to research, not a signal.".to_string()
    } else if scope == Scope::Tested {
        "Today's picks of every tested strategy, best evidence first. Only the ones marked with an edge did better than random same-size companies in testing.".to_string()
    } else if considered == 0 {
        "No strategy is frozen yet, so there is nothing to list. Backtest a strategy, then freeze it (`oe lab freeze`).".to_string()
    } else if any_t2 {
        "Some of these come from strategies that passed one held-out test (not untouched: earlier studies saw those years).".to_string()
    } else {
        "None of these strategies has passed a held-out test yet. These are backtest-only ideas."
            .to_string()
    };
    let mut caveats = vec![
        "Prices come from Stooq's file, which holds only companies that still trade; delisted companies are missing, which flatters every backtest.".to_string(),
        format!("{trials} strategies have been tried on the development window and the holdout has been looked at {looks} time(s): the more tries, the more a good-looking result can be luck."),
        "Medians in History describe typical filings, not a portfolio; a backtest can differ from them.".to_string(),
    ];
    if stale {
        caveats.insert(0, format!("Prices are {age} days old (the file ends {end}): these picks are shown greyed out."));
    }
    Ok(Recommendations {
        as_of: as_of.to_string(),
        price_end: end.to_string(),
        price_age_days: age,
        stale,
        heading,
        sentence: SENTENCE,
        frozen_strategies: considered,
        trials,
        holdout_looks: looks,
        rows,
        caveats,
    })
}

pub fn markdown(r: &Recommendations) -> String {
    let mut o = String::new();
    let _ = writeln!(o, "# Recommendations as of {}\n", r.as_of);
    let _ = writeln!(o, "{}\n", r.sentence);
    let _ = writeln!(o, "**{}**\n", r.heading);
    for c in &r.caveats {
        let _ = writeln!(o, "- {c}");
    }
    let _ = writeln!(o);
    for (i, row) in r.rows.iter().enumerate() {
        let _ = writeln!(
            o,
            "## {}. {} {}{}\n",
            i + 1,
            row.name
                .clone()
                .unwrap_or_else(|| format!("CIK {}", row.issuer_cik)),
            row.ticker
                .as_ref()
                .map(|t| format!("({t}) "))
                .unwrap_or_default(),
            if row.serious {
                "— SELECTED, BUT WITH A SERIOUS WARNING"
            } else {
                ""
            }
        );
        let _ = writeln!(o, "Evidence tier **{}**.\n", row.best_tier.code());
        let _ = writeln!(o, "**Why:**");
        for p in &row.picks {
            let _ = writeln!(
                o,
                "- `{}` ({}), filing known {}, receipt {}{}{}{}",
                p.strategy,
                p.tier.code(),
                p.known_on,
                p.receipt,
                p.excess_lo
                    .zip(p.excess_mean)
                    .map(|(lo, m)| format!(
                        "; {} excess vs placebo {} (lower end {})",
                        if p.from_holdout {
                            "holdout"
                        } else {
                            "development"
                        },
                        pct(m),
                        pct(lo)
                    ))
                    .unwrap_or_default(),
                p.deflated_sharpe
                    .filter(|x| x.is_finite())
                    .map(|x| format!(", deflated Sharpe {x:.2}"))
                    .unwrap_or_default(),
                p.forward
                    .as_ref()
                    .map(|f| format!("; forward: {f}"))
                    .unwrap_or_default(),
            );
        }
        let _ = writeln!(o, "\n**What the gathered evidence says:**");
        for e in &row.evidence {
            let _ = writeln!(o, "- {e}");
        }
        let _ = writeln!(o, "\n**Against:**");
        if row.against.is_empty() {
            let _ = writeln!(
                o,
                "- nothing found in the last 180 days (that is not proof of safety)"
            );
        }
        for f in &row.against {
            let _ = writeln!(o, "- [{}] {}", f.severity, f.text);
        }
        let _ = writeln!(o);
    }
    o
}
