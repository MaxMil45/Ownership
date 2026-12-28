//! Form 13F holdings (migration `0012_13f`, ADR 0012): load a data set, link
//! holdings to companies, rebuild each manager's quarterly positions, and
//! answer "what does this fund hold" and "who holds this company".
//!
//! CUSIPs are read from the data set only in memory: holdings are linked to
//! a company by the issuer name most filers wrote for the same CUSIP issuer
//! (its first six characters), matched against the issuer names of Forms
//! 3/4/5 in the ledger. Only the company's CIK is stored.

use crate::db::{check_schema, StoreError};
use crate::rows::copy_field;
use oe_bulk::f13::{DataSet, Filing13f, Holding, Read13f};
use oe_core::text::name_tokens;
use oe_core::Date;
use postgres::Client;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write;

// ---------------------------------------------------------------------------
// Linking holdings to companies

/// Words that do not tell companies apart in 13F and Form 4 names: legal
/// forms and states of incorporation (`/DE/`, `DEL`, `NEW`), share classes
/// written into the name, and joining words.
const NOISE: &[&str] = &[
    "OF",
    "ONT",
    "QUE",
    "ADS",
    "ADRS",
    "NPV",
    "AND",
    "DE",
    "DEL",
    "NEW",
    "MD",
    "NY",
    "PA",
    "NJ",
    "MA",
    "VA",
    "OH",
    "TX",
    "CA",
    "MN",
    "WA",
    "FL",
    "GA",
    "IL",
    "MI",
    "WI",
    "CT",
    "CO",
    "INC",
    "INCORPORATED",
    "CORP",
    "CORPORATION",
    "COMPANY",
    "LTD",
    "LIMITED",
    "PLC",
    "SA",
    "NV",
    "AG",
    "AKTIENGESELLSCHAFT",
    "SE",
    "LP",
    "LLC",
    "HOLDING",
    "HOLDINGS",
    "HLDGS",
    "HLDG",
    "GROUP",
    "GRP",
    "CL",
    "CLASS",
    "COM",
    "ORD",
    "SHS",
    "ADR",
    "SPONSORED",
    "SPON",
    "THE",
];

/// Short forms used in 13F names and their long forms in Form 4 names.
pub(crate) const SHORT: &[(&str, &str)] = &[
    ("INTL", "INTERNATIONAL"),
    ("MATLS", "MATERIALS"),
    ("TRANS", "TRANSPORT"),
    ("TRANSN", "TRANSPORTATION"),
    ("PPTY", "PROPERTY"),
    ("SYSTEMS", "SYSTEMS"),
    ("PARTNRS", "PARTNERS"),
    ("MACHS", "MACHINES"),
    ("PAC", "PACIFIC"),
    ("HLDNGS", "HOLDINGS"),
    ("MANUFAC", "MANUFACTURING"),
    ("MANUFACTURIN", "MANUFACTURING"),
    ("MFG", "MANUFACTURING"),
    ("MATL", "MATERIALS"),
    ("TECHN", "TECHNOLOGIES"),
    ("TECHNOLOG", "TECHNOLOGIES"),
    ("SEMICONDUCTR", "SEMICONDUCTOR"),
    ("CORPORATIO", "CORPORATION"),
    ("TR", "TRUST"),
    ("FD", "FUND"),
    ("FDS", "FUNDS"),
    ("MANAGMT", "MANAGEMENT"),
    ("MGT", "MANAGEMENT"),
    ("SVC", "SERVICES"),
    ("ELEC", "ELECTRIC"),
    ("ENERGI", "ENERGY"),
    ("TECHNOLOGIE", "TECHNOLOGIES"),
    ("TECHNOLOGY", "TECHNOLOGIES"),
    ("TECH", "TECHNOLOGIES"),
    ("SYS", "SYSTEMS"),
    ("SVCS", "SERVICES"),
    ("PHARMACEUTICAL", "PHARMACEUTICALS"),
    ("PHARMACEUTICALS", "PHARMACEUTICALS"),
    ("FINL", "FINANCIAL"),
    ("BANCORPORATION", "BANCORP"),
    ("MGMT", "MANAGEMENT"),
    ("COMMUNICATIONS", "COMMUNICATIONS"),
    ("COMMUNICATION", "COMMUNICATIONS"),
    ("ENTMT", "ENTERTAINMENT"),
    ("PPTYS", "PROPERTIES"),
    ("RLTY", "REALTY"),
    ("BK", "BANK"),
    ("NATL", "NATIONAL"),
    ("AMER", "AMERICA"),
    ("RES", "RESOURCES"),
    ("INDS", "INDUSTRIES"),
    ("MTRS", "MOTORS"),
    ("LABS", "LABORATORIES"),
    ("SOLUTIONS", "SOLUTIONS"),
];

/// Collapses common dotted legal suffixes (`N.V.`, `S.A.`, `L.P.`, `L.L.C.`,
/// `P.L.C.`, `A.G.`) before tokenizing so `ASML HOLDING N.V.` and `ASML HOLDING
/// NV` produce the same key instead of leaving stray single letters (`N`, `V`).
fn collapse_dotted_suffixes(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        // Match a boundary-anchored sequence of 2–3 single ASCII letters separated by '.'
        // (e.g. "N.V.", "S.A.", "L.P.", "P.L.C.", "L.L.C.", "A.G.").
        let at_start = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
        if at_start && bytes[i].is_ascii_alphabetic() && i + 2 < bytes.len() && bytes[i + 1] == b'.'
        {
            let mut j = i;
            let mut letters = String::new();
            while j < bytes.len() && bytes[j].is_ascii_alphabetic() {
                if j + 1 < bytes.len() && bytes[j + 1] == b'.' {
                    letters.push(bytes[j].to_ascii_uppercase() as char);
                    j += 2;
                } else if !letters.is_empty()
                    && (j + 1 == bytes.len() || !bytes[j + 1].is_ascii_alphanumeric())
                {
                    letters.push(bytes[j].to_ascii_uppercase() as char);
                    j += 1;
                    break;
                } else {
                    letters.clear();
                    break;
                }
            }
            let at_end = j == bytes.len() || !bytes[j].is_ascii_alphanumeric();
            if at_end && matches!(letters.as_str(), "NV" | "SA" | "LP" | "LLC" | "PLC" | "AG") {
                out.push_str(&letters);
                i = j;
                continue;
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// A company name reduced to what tells it apart: `BANK OF AMERICA CORP /DE/`
/// and `BANK AMER CORP` both give `AMERICABANK`. Tokens are sorted and
/// joined without spaces, so `UNITEDHEALTH` and `UNITED HEALTH` meet.
/// Empty when nothing is left.
pub fn issuer_key(name: &str) -> String {
    let clean = collapse_dotted_suffixes(&strip_state_suffix(name).replace('&', " AND "));
    let mut words: Vec<String> = name_tokens(&clean)
        .into_iter()
        .map(|t| {
            SHORT
                .iter()
                .find(|(s, _)| *s == t)
                .map_or(t, |(_, l)| (*l).to_string())
        })
        .filter(|t| !NOISE.contains(&t.as_str()))
        .collect();
    words.sort();
    words.dedup();
    words.concat()
}

/// The SEC's state or country suffix on a company name: `CITIZENS FINANCIAL
/// GROUP INC/RI`, `BANK OF AMERICA CORP /DE/`, `Brookfield Corp /ON/` lose
/// the `/RI`, `/DE/`, `/ON/`, `/CAN/`. Only a final one to three letters
/// after a slash.
pub fn strip_state_suffix(name: &str) -> &str {
    let t = name.trim_end();
    let t2 = t.strip_suffix('/').unwrap_or(t);
    if let Some(at) = t2.rfind('/') {
        let tail = &t2[at + 1..];
        if (1..=3).contains(&tail.len()) && tail.chars().all(|c| c.is_ascii_alphabetic()) {
            return t2[..at].trim_end();
        }
    }
    t
}

/// A company in the SEC's ticker list with more tickers than
/// [`MAX_TICKERS_PER_COMPANY`] is a trust of many funds only when its name
/// says so; a company with several preferred shares (Brookfield, Canadian
/// banks) is not.
pub fn fund_trust_name(name: &str) -> bool {
    let name = strip_state_suffix(name);
    let words = name_tokens(name);
    // Explicit fund markers take precedence even for real estate funds.
    // Match whole words so BancShares, TrustCo and Transition stay intact.
    if words.iter().any(|word| {
        matches!(
            word.as_str(),
            "FUND"
                | "FUNDS"
                | "FDS"
                | "ETF"
                | "ETFS"
                | "SERIES"
                | "PORTFOLIO"
                | "PORTFOLIOS"
                | "SHARES"
                | "ISHARES"
                | "PROSHARES"
                | "SPDR"
                | "VANECK"
        )
    }) || name.eq_ignore_ascii_case("Invesco")
    {
        return true;
    }
    // Keep ambiguous trusts (e.g. VS Trust) out. Recognize common REIT
    // endings only when the property description immediately precedes TRUST.
    words.iter().enumerate().any(|(i, word)| {
        matches!(word.as_str(), "TRUST" | "TR")
            && !matches!(
                words[..i].last().map(String::as_str),
                Some("REALTY" | "HOTEL" | "HOSPITALITY" | "LODGING" | "PROPERTY")
            )
    })
}

// Preserve the reviewed candidate set for lobbying and N-PX until changes
// to those links have been checked by hand.
fn reviewed_name_book_exclusion(name: &str) -> bool {
    let n = name.to_ascii_uppercase();
    [
        " TRUST",
        " TR",
        "FUND",
        "FDS",
        "ETF",
        "SERIES",
        "PORTFOLIO",
        "SHARES",
        "ISHARES",
        "SPDR",
    ]
    .iter()
    .any(|w| n.contains(w) || n.ends_with(w.trim()))
}

/// Issuer names to link 13F holdings with.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct IssuerIndex {
    /// Name key → company CIK, or `None` when the key is ambiguous.
    pub names: HashMap<String, Option<i64>>,
    /// Companies known only from the SEC's ticker list (no Forms 3/4/5).
    pub sec_only: HashSet<i64>,
    /// Each company's shares outstanding by quarter (`issuer_shares`), for
    /// the size check in [`link_holdings_checked`]; empty before
    /// `oe shares-outstanding` has run.
    pub outstanding: ShareCounts,
}

/// Shares outstanding per company and quarter end.
pub type ShareCounts = HashMap<i64, BTreeMap<Date, f64>>;

/// A company's counts to judge holdings of `quarter` by: the one then (that
/// quarter's, else the latest before it) and its latest. Both, because either
/// can be far too small for an old quarter: the latest after a reverse split
/// (General Electric), the old one before a split.
fn counts_at(counts: &ShareCounts, cik: i64, quarter: Option<Date>) -> [Option<f64>; 2] {
    let c = counts.get(&cik);
    let then = c.zip(quarter).and_then(|(c, q)| c.range(..=q).next_back());
    let latest = c.and_then(|c| c.iter().next_back());
    [then, latest].map(|x| x.map(|(_, n)| *n).filter(|n| *n > 0.0))
}

/// The shares all managers report for one CUSIP issuer may be at most this
/// many times the company's shares outstanding (lent shares are counted by
/// lender and borrower, and a restatement repeats its report). More means it
/// is another security.
pub const MAX_HELD_TO_OUTSTANDING: f64 = 3.0;

/// A CIK with more tickers than this in the SEC's list is a trust of many
/// funds (iShares Trust, Vanguard funds): linking its name would add up
/// different funds on one company page, so it is left out.
pub const MAX_TICKERS_PER_COMPANY: usize = 3;

/// Resolves all Form 3/4/5 `(cik, last_filing_day)` candidates that reduce to
/// one `issuer_key`. Order-independent:
/// 1. A single CIK links directly.
/// 2. If the newest CIK filed more than two years (730 days) after every other
///    candidate, it wins (renamed/reincorporated company whose old CIK stopped
///    filing).
/// 3. Otherwise, if exactly one candidate is currently listed in `sec_company`
///    (and not a multi-fund trust), it wins (recent holding-company
///    reorganization such as Exxon Mobil or an unlisted operating partnership
///    beside a listed REIT).
/// 4. Otherwise ambiguous (`None`).
pub(crate) fn resolve_form_key(
    candidates: &[(i64, i64)],
    sec_listed: &HashSet<i64>,
) -> Option<i64> {
    let mut by_cik: HashMap<i64, i64> = HashMap::new();
    for &(cik, day) in candidates {
        by_cik
            .entry(cik)
            .and_modify(|d| *d = (*d).max(day))
            .or_insert(day);
    }
    let mut ranked: Vec<(i64, i64)> = by_cik.into_iter().collect();
    if ranked.is_empty() {
        return None;
    }
    if ranked.len() == 1 {
        return Some(ranked[0].0);
    }
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    if ranked[0].1 - ranked[1].1 > 730 {
        return Some(ranked[0].0);
    }
    let listed: Vec<i64> = ranked
        .iter()
        .map(|&(cik, _)| cik)
        .filter(|cik| sec_listed.contains(cik))
        .collect();
    if listed.len() == 1 {
        return Some(listed[0]);
    }
    None
}

/// Issuer name keys from the ledger's Forms 3/4/5, then from the SEC's
/// ticker list (`sec_company`) for names the forms do not have. Forms:
/// when two companies share a key, the one that filed last wins if it is more
/// than two years newer than every other filer, or if it is the only currently
/// listed company in `sec_company`; otherwise ambiguous.
/// The list never overrides a name from the forms, so it cannot undo a link.
pub fn issuer_name_index(client: &mut Client) -> Result<IssuerIndex, StoreError> {
    issuer_index_excluding(client, fund_trust_name)
}

pub(crate) fn reviewed_name_index(client: &mut Client) -> Result<IssuerIndex, StoreError> {
    issuer_index_excluding(client, reviewed_name_book_exclusion)
}

fn issuer_index_excluding(
    client: &mut Client,
    exclude: fn(&str) -> bool,
) -> Result<IssuerIndex, StoreError> {
    check_schema(client)?;
    // key -> all (cik, last filing day as days since 1970)
    let mut form_candidates: HashMap<String, Vec<(i64, i64)>> = HashMap::new();
    let mut form_ciks: HashSet<i64> = HashSet::new();
    // Trusts of many funds (iShares Trust files Forms 3/4/5 too): never a
    // company page, whatever names they file under.
    let trusts: HashSet<i64> = client
        .query(
            "SELECT cik, min(name) FROM sec_company GROUP BY cik HAVING count(*) > $1",
            &[&(MAX_TICKERS_PER_COMPANY as i64)],
        )?
        .iter()
        .filter(|r| exclude(r.get(1)))
        .map(|r| r.get(0))
        .chain(
            client
                .query("SELECT cik FROM sec_fund_trust WHERE series >= 2", &[])?
                .iter()
                .map(|r| r.get::<_, i64>(0)),
        )
        .collect();
    let sec_rows: Vec<(i64, String)> = client
        .query("SELECT cik, min(name) FROM sec_company GROUP BY cik", &[])?
        .iter()
        .map(|r| (r.get::<_, i64>(0), r.get::<_, String>(1)))
        .filter(|(cik, _)| !trusts.contains(cik))
        .collect();
    let sec_listed: HashSet<i64> = sec_rows.iter().map(|(cik, _)| *cik).collect();
    for row in client.query(
        "SELECT i.issuer_cik, i.issuer_name,
                (extract(epoch FROM max(f.accepted_at)) / 86400)::bigint
         FROM ownership_issuer i JOIN filing f USING (accession)
         GROUP BY i.issuer_cik, i.issuer_name",
        &[],
    )? {
        let cik: i64 = row.get(0);
        let last: i64 = row.get(2);
        if trusts.contains(&cik) {
            continue;
        }
        form_ciks.insert(cik);
        let key = issuer_key(row.get(1));
        if key.len() < 2 {
            continue;
        }
        form_candidates.entry(key).or_default().push((cik, last));
    }
    let mut index = IssuerIndex {
        names: form_candidates
            .into_iter()
            .map(|(k, v)| (k, resolve_form_key(&v, &sec_listed)))
            .collect(),
        sec_only: HashSet::new(),
        outstanding: ShareCounts::new(),
    };
    for r in client.query(
        "SELECT issuer_cik, period::text, shares FROM issuer_shares",
        &[],
    )? {
        if let Ok(quarter) = r.get::<_, &str>(1).parse::<Date>() {
            index
                .outstanding
                .entry(r.get(0))
                .or_default()
                .insert(quarter, r.get(2));
        }
    }
    // The SEC's list: one current name per company.
    let mut listed: HashMap<String, Option<i64>> = HashMap::new();
    for (cik, name) in sec_rows {
        let key = issuer_key(&name);
        if key.len() < 2 || index.names.contains_key(&key) {
            continue;
        }
        listed
            .entry(key)
            .and_modify(|v| {
                if *v != Some(cik) {
                    *v = None;
                }
            })
            .or_insert(Some(cik));
    }
    for (key, cik) in listed {
        if let Some(c) = cik {
            if !form_ciks.contains(&c) {
                index.sec_only.insert(c);
            }
        }
        index.names.insert(key, cik);
    }
    // Former names (`issuer_alias`, `oe aliases`): a 13F filed under an old
    // name still links. Never overrides a current name; a former name shared
    // by two companies is ambiguous.
    let known: HashSet<i64> = form_ciks
        .iter()
        .copied()
        .chain(index.sec_only.iter().copied())
        .collect();
    let aliases: Vec<(i64, String)> = client
        .query("SELECT cik, name FROM issuer_alias", &[])?
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect();
    add_alias_keys(&mut index.names, &aliases, &known, &trusts);
    Ok(index)
}

/// Add former-name keys to `names` (see [`issuer_name_index`]).
pub fn add_alias_keys(
    names: &mut HashMap<String, Option<i64>>,
    aliases: &[(i64, String)],
    known: &HashSet<i64>,
    trusts: &HashSet<i64>,
) {
    let current: HashSet<String> = names.keys().cloned().collect();
    let mut added: HashMap<String, Option<i64>> = HashMap::new();
    for (cik, name) in aliases {
        if trusts.contains(cik) || !known.contains(cik) {
            continue;
        }
        let key = issuer_key(name);
        if key.len() < 2 || current.contains(&key) {
            continue;
        }
        added
            .entry(key)
            .and_modify(|v| {
                if *v != Some(*cik) {
                    *v = None;
                }
            })
            .or_insert(Some(*cik));
    }
    names.extend(added);
}

/// One CUSIP issuer's names: (issuer part, names written in all, each
/// name key with its count, most written first).
type Ranked<'a> = (&'a str, usize, Vec<(&'a String, usize)>);

/// In the first pass a name must have at least 1 / this share of the names
/// written for a CUSIP issuer to link it (a fifth).
pub const MIN_VOTE_SHARE_INVERSE: usize = 5;

/// The company CIK for each holding, by the CUSIP's issuer part: the names
/// filers wrote for it, most written first, until one names a single
/// company in `index`.
pub fn link_holdings(
    holdings: &[Holding],
    index: &HashMap<String, Option<i64>>,
) -> Vec<Option<i64>> {
    link_holdings_checked(holdings, index, &ShareCounts::new(), &HashMap::new())
}

/// [`link_holdings`], refusing a company whose shares outstanding
/// (`outstanding`) are far fewer than the shares all managers report for
/// the CUSIP issuer: a fund family's trust, an ETF or another company that
/// a few filers named by mistake ("SPDR Series Trust" holdings, billions of
/// shares, are not a company of 275 million).
///
/// A CUSIP issuer this leaves unlinked gets a second look when `quarters`
/// (the quarter each accession reports) is given: a data set also holds late
/// reports of dozens of older quarters, and adding them up refused Crocs
/// (3.2 times outstanding over 21 quarters, 1.1 in the main one); a
/// later reverse split refused General Electric for 2021. The company of the
/// name most filers wrote is then judged on the quarter most of the holdings
/// are of, against its count then or now ([`counts_at`]). Only for that name
/// and only for gaps: "Janus Henderson", written by a few for its ETF trust,
/// fits on one quarter alone, and a successor that took over a name must not
/// take holdings the predecessor already has.
pub fn link_holdings_checked(
    holdings: &[Holding],
    index: &HashMap<String, Option<i64>>,
    outstanding: &ShareCounts,
    quarters: &HashMap<&str, Date>,
) -> Vec<Option<i64>> {
    let mut by_quarter: HashMap<&str, BTreeMap<Option<Date>, Vec<f64>>> = HashMap::new();
    for h in holdings {
        if h.cusip.len() >= 6 && h.put_call.is_none() && h.share_type == "SH" {
            by_quarter
                .entry(&h.cusip[..6])
                .or_default()
                .entry(quarters.get(h.accession.as_str()).copied())
                .or_default()
                .push(h.shares);
        }
    }
    // A single report of more shares than the company has is a filing
    // error (a dollar value in the shares column): left out of the sum, so
    // a few such rows cannot hide AutoZone from its own holdings.
    let within = |shares: &mut dyn Iterator<Item = &f64>, outstanding: Option<f64>| -> bool {
        outstanding
            .is_none_or(|o| shares.filter(|s| **s <= o).sum::<f64>() <= MAX_HELD_TO_OUTSTANDING * o)
    };
    let fits = |issuer: &str, cik: i64| -> bool {
        by_quarter.get(issuer).is_none_or(|quarters| {
            let [_, latest] = counts_at(outstanding, cik, None);
            within(&mut quarters.values().flatten(), latest)
        })
    };
    let mut votes: HashMap<&str, HashMap<String, usize>> = HashMap::new();
    for h in holdings {
        if h.cusip.len() < 6 {
            continue;
        }
        *votes
            .entry(&h.cusip[..6])
            .or_default()
            .entry(issuer_key(&h.issuer_name))
            .or_default() += 1;
    }
    // Pass 1: a CUSIP issuer links through a name with at least a fifth of
    // the names written for it (most written first).
    // Pass 2: one still unlinked may use a rarer name with at least 1% of
    // the names, if it fits the company's size. Without this rule a
    // few filers' mistakes decided for everyone: Shopify's holdings went to
    // Blackstone, whose name some filers wrote against Shopify's CUSIP.
    // Without pass 2, companies whose usual 13F spelling is short
    // ("APPLIED MATLS INC") and whose full name only a few filers write
    // would stay unlinked.
    let mut ranked_of: Vec<Ranked> = votes
        .iter()
        .map(|(issuer, names)| {
            let mut r: Vec<(&String, usize)> = names.iter().map(|(k, n)| (k, *n)).collect();
            r.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
            (*issuer, names.values().sum(), r)
        })
        .collect();
    ranked_of.sort_by(|a, b| a.0.cmp(b.0));
    let mut chosen: HashMap<&str, Option<i64>> = HashMap::new();
    for (issuer, total, ranked) in &ranked_of {
        let cik = ranked
            .iter()
            .filter(|(k, n)| k.len() >= 2 && n * MIN_VOTE_SHARE_INVERSE >= *total)
            .filter_map(|(k, _)| index.get(*k).copied().flatten())
            .find(|c| fits(issuer, *c));
        if let Some(c) = cik {
            chosen.insert(issuer, Some(c));
        }
    }
    for (issuer, total, ranked) in &ranked_of {
        if chosen.contains_key(issuer) {
            continue;
        }
        // A rarer name needs at least 1% of the names written here (IBM's
        // full name: 2%; Blackstone on Shopify's CUSIP: 0.1%), and must fit
        // the company's size.
        let cik = ranked
            .iter()
            .filter(|(k, n)| k.len() >= 2 && n * 100 >= *total)
            .filter_map(|(k, _)| index.get(*k).copied().flatten())
            .find(|c| fits(issuer, *c));
        chosen.insert(issuer, cik);
    }
    // Pass 3: the gaps, judged on the main quarter (see above).
    for (issuer, _, ranked) in &ranked_of {
        if quarters.is_empty() || chosen.get(issuer).copied().flatten().is_some() {
            continue;
        }
        let Some(cik) = ranked
            .first()
            .filter(|(k, _)| k.len() >= 2)
            .and_then(|(k, _)| index.get(*k).copied().flatten())
        else {
            continue;
        };
        // The quarter with the most holdings; the later one on a tie.
        let main = by_quarter
            .get(issuer)
            .and_then(|q| q.iter().max_by_key(|(_, v)| v.len()));
        if main.is_some_and(|(q, shares)| {
            counts_at(outstanding, cik, *q)
                .into_iter()
                .flatten()
                .any(|o| within(&mut shares.iter(), Some(o)))
        }) {
            chosen.insert(issuer, Some(cik));
        }
    }
    holdings
        .iter()
        .map(|h| {
            h.cusip
                .get(..6)
                .and_then(|i| chosen.get(i).copied().flatten())
        })
        .collect()
}

/// The same security across one manager's quarters.
pub fn security_key(h: &Holding, issuer_cik: Option<i64>) -> String {
    let class = name_tokens(&h.class_title).join(" ");
    let pc = h.put_call.as_deref().unwrap_or("");
    match issuer_cik {
        Some(c) => format!("c{c}|{class}|{pc}|{}", h.share_type),
        None => format!(
            "n{}|{class}|{pc}|{}",
            issuer_key(&h.issuer_name),
            h.share_type
        ),
    }
}

// ---------------------------------------------------------------------------
// Loading

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct F13LoadReport {
    /// The data set was loaded before: nothing written.
    pub already_loaded: bool,
    pub filings: u64,
    pub holdings: u64,
    pub linked: u64,
}

use crate::rows::{copy_opt as opt, copy_opt_num as optn};

/// Loads one data set in one transaction. Filings already in the ledger
/// (from an overlapping data set) are skipped with their holdings.
/// Stores the other managers of filings already loaded (rows of unknown
/// filings are skipped); safe to repeat. Returns (rows read, new rows).
pub fn load_other_managers(
    client: &mut Client,
    rows: &[oe_bulk::f13::OtherManager],
) -> Result<(usize, usize), StoreError> {
    check_schema(client)?;
    let mut added = 0usize;
    for chunk in rows.chunks(5000) {
        let acc: Vec<&str> = chunk.iter().map(|r| r.accession.as_str()).collect();
        let kind: Vec<&str> = chunk.iter().map(|r| r.kind.as_str()).collect();
        let seq: Vec<i32> = chunk.iter().map(|r| r.sequence).collect();
        let cik: Vec<Option<i64>> = chunk.iter().map(|r| r.cik.map(|c| c as i64)).collect();
        let name: Vec<&str> = chunk.iter().map(|r| r.name.as_str()).collect();
        added += client.execute(
            "INSERT INTO f13_other_manager (accession, kind, sequence, other_cik, other_name)
             SELECT u.a, u.k, u.s, u.c, u.n
             FROM unnest($1::text[], $2::text[], $3::int[], $4::bigint[], $5::text[]) AS u(a, k, s, c, n)
             JOIN f13_filing f ON f.accession = u.a
             ON CONFLICT DO NOTHING",
            &[&acc, &kind, &seq, &cik, &name],
        )? as usize;
    }
    Ok((rows.len(), added))
}

/// Which 13F data-set zip files have already had their other-manager tables loaded.
pub fn loaded_other_manager_sets(client: &mut Client) -> Result<HashSet<String>, StoreError> {
    check_schema(client)?;
    Ok(client
        .query("SELECT data_set FROM f13_other_manager_set", &[])?
        .iter()
        .map(|r| r.get(0))
        .collect())
}

/// Records that `data_set` had its other-manager rows loaded so later runs skip it.
pub fn mark_other_manager_set(
    client: &mut Client,
    data_set: &str,
    rows: usize,
) -> Result<(), StoreError> {
    check_schema(client)?;
    client.execute(
        "INSERT INTO f13_other_manager_set (data_set, rows) VALUES ($1, $2)
         ON CONFLICT (data_set) DO UPDATE SET rows = EXCLUDED.rows, loaded_at = now()",
        &[&data_set, &(rows as i64)],
    )?;
    Ok(())
}

pub fn load_data_set(
    client: &mut Client,
    ds: &DataSet,
    url: &str,
    read: &Read13f,
    links: &[Option<i64>],
    sec_only: &HashSet<i64>,
) -> Result<F13LoadReport, StoreError> {
    check_schema(client)?;
    let mut report = F13LoadReport::default();
    let done: bool = client
        .query_one(
            "SELECT EXISTS (SELECT 1 FROM f13_data_set WHERE name = $1)",
            &[&ds.name],
        )?
        .get(0);
    if done {
        report.already_loaded = true;
        return Ok(report);
    }
    let accessions: Vec<&str> = read.filings.iter().map(|f| f.accession.as_str()).collect();
    let known: HashSet<String> = client
        .query(
            "SELECT accession FROM f13_filing WHERE accession = ANY($1)",
            &[&accessions],
        )?
        .iter()
        .map(|r| r.get(0))
        .collect();
    let new: Vec<&Filing13f> = read
        .filings
        .iter()
        .filter(|f| !known.contains(&f.accession))
        .collect();
    let new_set: HashSet<&str> = new.iter().map(|f| f.accession.as_str()).collect();

    let mut tx = client.transaction()?;
    let linked = links.iter().filter(|l| l.is_some()).count() as i32;
    tx.execute(
        "INSERT INTO f13_data_set (name, url, starts_on, ends_on, filings, holdings, linked_holdings)
         VALUES ($1, $2, $3::text::date, $4::text::date, $5, $6, $7)",
        &[
            &ds.name,
            &url,
            &ds.start.to_string(),
            &ds.end.to_string(),
            &(new.len() as i32),
            &(read.holdings.len() as i32),
            &linked,
        ],
    )?;
    {
        let mut w = tx.copy_in(
            "COPY f13_filing (accession, filer_cik, filer_name, period, filed_on, submission_type,
                 report_type, is_amendment, amendment_no, amendment_type, entry_total, value_total, data_set)
             FROM STDIN",
        )?;
        for f in &new {
            let line = [
                copy_field(&f.accession),
                f.filer_cik.to_string(),
                copy_field(&f.filer_name),
                f.period.to_string(),
                f.filed_on.to_string(),
                copy_field(&f.submission_type),
                copy_field(&f.report_type),
                f.is_amendment.to_string(),
                optn(f.amendment_no),
                opt(f.amendment_type.as_deref()),
                optn(f.entry_total),
                optn(f.value_total),
                copy_field(&ds.name),
            ]
            .join("\t");
            w.write_all(line.as_bytes())?;
            w.write_all(b"\n")?;
            report.filings += 1;
        }
        w.finish()?;
    }
    {
        let mut w = tx.copy_in(
            "COPY f13_holding (accession, line, issuer_cik, issuer_name, class_title, figi, put_call,
                 share_type, shares, value_usd, security_key) FROM STDIN",
        )?;
        let mut line_of: HashMap<&str, i32> = HashMap::new();
        for (h, link) in read.holdings.iter().zip(links) {
            if !new_set.contains(h.accession.as_str()) {
                continue;
            }
            let n = line_of.entry(h.accession.as_str()).or_insert(0);
            *n += 1;
            let line = [
                copy_field(&h.accession),
                n.to_string(),
                optn(*link),
                copy_field(&h.issuer_name),
                copy_field(&h.class_title),
                opt(h.figi.as_deref()),
                opt(h.put_call.as_deref()),
                copy_field(&h.share_type),
                h.shares.to_string(),
                h.value.to_string(),
                copy_field(&security_key(h, *link)),
            ]
            .join("\t");
            w.write_all(line.as_bytes())?;
            w.write_all(b"\n")?;
            report.holdings += 1;
            if link.is_some() {
                report.linked += 1;
            }
        }
        w.finish()?;
    }
    write_links(&mut tx, read, links, sec_only, &new_set)?;
    tx.commit()?;
    Ok(report)
}

/// The link rows of the holdings whose accession is in `only`, numbered as
/// on load (in reading order, per accession). Only the lines whose link is
/// not what `f13_holding` already carries get a row (`f13_link_override`,
/// migration 0035); the rest are read from the holding itself. The holdings
/// must be in the table (or in this transaction) already.
fn write_links(
    tx: &mut postgres::Transaction,
    read: &Read13f,
    links: &[Option<i64>],
    sec_only: &HashSet<i64>,
    only: &HashSet<&str>,
) -> Result<u64, StoreError> {
    tx.batch_execute(
        "CREATE TEMP TABLE f13_link_new (
             accession TEXT NOT NULL, line INTEGER NOT NULL, issuer_cik BIGINT,
             security_key TEXT NOT NULL, linked_by TEXT
         ) ON COMMIT DROP",
    )?;
    let mut w = tx.copy_in(
        "COPY f13_link_new (accession, line, issuer_cik, security_key, linked_by) FROM STDIN",
    )?;
    let mut line_of: HashMap<&str, i32> = HashMap::new();
    let mut linked = 0u64;
    for (h, link) in read.holdings.iter().zip(links) {
        if !only.contains(h.accession.as_str()) {
            continue;
        }
        let n = line_of.entry(h.accession.as_str()).or_insert(0);
        *n += 1;
        let by = link.map(|c| {
            if sec_only.contains(&c) {
                "sec_list"
            } else {
                "forms345"
            }
        });
        if link.is_some() {
            linked += 1;
        }
        let line = [
            copy_field(&h.accession),
            n.to_string(),
            optn(*link),
            copy_field(&security_key(h, *link)),
            opt(by),
        ]
        .join("\t");
        w.write_all(line.as_bytes())?;
        w.write_all(b"\n")?;
    }
    w.finish()?;
    tx.execute(
        "INSERT INTO f13_link_override (accession, line, issuer_cik, security_key, linked_by)
         SELECT n.accession, n.line, n.issuer_cik, n.security_key, n.linked_by
         FROM f13_link_new n
         JOIN f13_holding h ON h.accession = n.accession AND h.line = n.line
         WHERE n.issuer_cik IS DISTINCT FROM h.issuer_cik
            OR n.security_key <> h.security_key
            OR n.linked_by IS DISTINCT FROM (CASE WHEN h.issuer_cik IS NULL THEN NULL ELSE 'forms345' END)",
        &[],
    )?;
    Ok(linked)
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct F13RelinkReport {
    pub holdings: u64,
    pub linked: u64,
    pub by_sec_list: u64,
}

/// Replaces the links of one loaded data set's holdings (`read` is the same
/// zip read again). The holdings themselves are not touched.
pub fn relink_data_set(
    client: &mut Client,
    ds: &DataSet,
    read: &Read13f,
    links: &[Option<i64>],
    sec_only: &HashSet<i64>,
) -> Result<F13RelinkReport, StoreError> {
    check_schema(client)?;
    let mine: HashSet<String> = client
        .query(
            "SELECT accession FROM f13_filing WHERE data_set = $1",
            &[&ds.name],
        )?
        .iter()
        .map(|r| r.get(0))
        .collect();
    let only: HashSet<&str> = mine.iter().map(String::as_str).collect();
    let mut tx = client.transaction()?;
    tx.execute(
        "DELETE FROM f13_link_override l USING f13_filing f
         WHERE f.accession = l.accession AND f.data_set = $1",
        &[&ds.name],
    )?;
    let linked = write_links(&mut tx, read, links, sec_only, &only)?;
    let r = tx.query_one(
        "SELECT count(*), count(*) FILTER (WHERE l.linked_by = 'sec_list')
         FROM f13_holding_link l JOIN f13_filing f USING (accession) WHERE f.data_set = $1",
        &[&ds.name],
    )?;
    tx.commit()?;
    Ok(F13RelinkReport {
        holdings: r.get::<_, i64>(0) as u64,
        linked,
        by_sec_list: r.get::<_, i64>(1) as u64,
    })
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct F13BuildReport {
    pub positions: u64,
    /// Values filed in the wrong unit and put right.
    pub rescaled: u64,
    /// Positions whose share count as filed cannot be right (left out of
    /// company totals).
    pub suspect: u64,
    pub managers: u64,
    pub periods: u64,
    /// Quarters compared with the one before again, for the Funds pages.
    pub compared_quarters: u64,
}

/// Rebuilds the derived positions, managers and periods from every filing.
pub fn rebuild_positions(client: &mut Client) -> Result<F13BuildReport, StoreError> {
    check_schema(client)?;
    let mut tx = client.transaction()?;
    tx.batch_execute(
        "TRUNCATE f13_position, f13_manager, f13_period, f13_event_period, f13_event_cache;
         CREATE TEMP TABLE f13_effective ON COMMIT DROP AS
         WITH reports AS (
             SELECT accession, filer_cik, period, filed_on, is_amendment, amendment_type
             FROM f13_filing WHERE report_type <> '13F NOTICE'
         ), base AS (
             SELECT DISTINCT ON (filer_cik, period) accession, filer_cik, period, filed_on
             FROM reports
             WHERE NOT is_amendment OR coalesce(amendment_type, '') <> 'NEW HOLDINGS'
             ORDER BY filer_cik, period, filed_on DESC, accession DESC
         )
         SELECT b.accession, b.filer_cik, b.period, b.filed_on, b.accession AS base, 0::bigint AS rk FROM base b
         UNION ALL
         SELECT r.accession, r.filer_cik, r.period, r.filed_on, b.accession,
                row_number() OVER (PARTITION BY r.filer_cik, r.period ORDER BY r.filed_on, r.accession)
         FROM reports r JOIN base b USING (filer_cik, period)
         WHERE r.is_amendment AND r.amendment_type = 'NEW HOLDINGS'
           AND (r.filed_on, r.accession) > (b.filed_on, b.accession);
         INSERT INTO f13_position (filer_cik, period, security_key, issuer_cik, issuer_name, class_title,
                                   put_call, share_type, shares, value_usd, filed_on, accession)
         -- A NEW HOLDINGS amendment adds only securities not reported before
         -- (ADR 0012 addendum 7): a security already in the report it amends,
         -- or in an earlier amendment, keeps that earlier filing's lines; many
         -- such amendments repeat the whole report.
         WITH lines AS (
             -- The link: an override row where there is one, else the holding's
             -- own (what the f13_holding_link view says, without joining
             -- f13_holding to itself).
             SELECT e.filer_cik, e.period, e.filed_on, e.accession, e.rk,
                    CASE WHEN o.accession IS NULL THEN h.security_key ELSE o.security_key END AS security_key,
                    CASE WHEN o.accession IS NULL THEN h.issuer_cik ELSE o.issuer_cik END AS issuer_cik,
                    h.issuer_name, h.class_title, h.put_call, h.share_type, h.shares, h.value_usd
             FROM f13_effective e
             JOIN f13_holding h USING (accession)
             LEFT JOIN f13_link_override o ON o.accession = h.accession AND o.line = h.line
         ), first AS (
             SELECT filer_cik, period, security_key, min(rk) AS rk FROM lines GROUP BY 1, 2, 3
         )
         SELECT x.filer_cik, x.period, x.security_key, max(x.issuer_cik), min(x.issuer_name),
                min(x.class_title), min(x.put_call), min(x.share_type), sum(x.shares), sum(x.value_usd),
                max(x.filed_on), min(x.accession)
         FROM lines x JOIN first f USING (filer_cik, period, security_key, rk)
         GROUP BY x.filer_cik, x.period, x.security_key;
         ANALYZE f13_position;
         -- A value a thousand times too small (or large) against what the
         -- other managers wrote for the same security that quarter was filed
         -- in the wrong unit: put right and marked. Compare within each exact
         -- `security_key` (share class) first so multi-class equities like
         -- BRK.A vs BRK.B are never rescaled against the other class; fall
         -- back to the issuer-wide median only when a class has < 5 holders.
         CREATE TEMP TABLE f13_price_sec ON COMMIT DROP AS
         SELECT security_key, period,
                percentile_cont(0.5) WITHIN GROUP (ORDER BY value_usd / shares) AS median
         FROM f13_position
         WHERE share_type = 'SH' AND put_call IS NULL AND shares > 0 AND value_usd > 0
         GROUP BY 1, 2 HAVING count(*) >= 5;
         ALTER TABLE f13_price_sec ADD PRIMARY KEY (security_key, period);
         ANALYZE f13_price_sec;
         CREATE TEMP TABLE f13_price_iss ON COMMIT DROP AS
         SELECT split_part(security_key, '|', 1) AS issuer, period,
                percentile_cont(0.5) WITHIN GROUP (ORDER BY value_usd / shares) AS median
         FROM f13_position
         WHERE share_type = 'SH' AND put_call IS NULL AND shares > 0 AND value_usd > 0
         GROUP BY 1, 2 HAVING count(*) >= 5;
         ALTER TABLE f13_price_iss ADD PRIMARY KEY (issuer, period);
         ANALYZE f13_price_iss;
         -- A class whose own median is 1,000 times off the company's was mostly
         -- filed in the wrong unit: judge its lines by the company's median.
         UPDATE f13_price_sec s SET median = i.median
         FROM f13_price_iss i
         WHERE i.issuer = split_part(s.security_key, '|', 1) AND i.period = s.period AND i.median > 0
           AND (s.median BETWEEN i.median * 800 AND i.median * 1250
             OR s.median BETWEEN i.median / 1250 AND i.median / 800)
           AND split_part(s.security_key, '|', 2) !~ '(^(W EXP|RIGHT|RTS?\\M|WTS?\\M|NOTE|DEB|DBCV)|WARRANT|CONV\\M.*(NOTE|NT|DEB|BOND|BD))';
         WITH med AS (
             SELECT p.filer_cik, p.period, p.security_key,
                    coalesce(ps.median, pi.median) AS median
             FROM f13_position p
             LEFT JOIN f13_price_sec ps ON ps.security_key = p.security_key AND ps.period = p.period
             LEFT JOIN f13_price_iss pi ON pi.issuer = split_part(p.security_key, '|', 1) AND pi.period = p.period
             WHERE p.share_type = 'SH' AND p.put_call IS NULL AND p.shares > 0 AND p.value_usd > 0
         )
         UPDATE f13_position p
         SET value_usd = p.value_usd * CASE WHEN p.value_usd / p.shares < pr.median THEN 1000 ELSE 0.001 END,
             value_scaled = CASE WHEN p.value_usd / p.shares < pr.median THEN 3 ELSE -3 END
         FROM med pr
         WHERE p.filer_cik = pr.filer_cik AND p.period = pr.period AND p.security_key = pr.security_key
           AND pr.median > 0
           AND ((p.value_usd / p.shares BETWEEN pr.median / 3000 AND pr.median / 300)
             OR (p.value_usd / p.shares BETWEEN pr.median * 300 AND pr.median * 3000));
         -- Lines no median can judge follow the unit of the rest of the report.
         WITH unit AS (
             SELECT p.filer_cik, p.period,
                    count(*) FILTER (WHERE p.value_scaled = 3) AS up,
                    count(*) FILTER (WHERE p.value_scaled = -3) AS down, count(*) AS judged
             FROM f13_position p
             LEFT JOIN f13_price_sec ps ON ps.security_key = p.security_key AND ps.period = p.period
             LEFT JOIN f13_price_iss pi ON pi.issuer = split_part(p.security_key, '|', 1) AND pi.period = p.period
             WHERE p.share_type = 'SH' AND p.put_call IS NULL AND p.shares > 0 AND p.value_usd > 0
               AND coalesce(ps.median, pi.median) > 0
             GROUP BY 1, 2
         )
         UPDATE f13_position p
         SET value_usd = p.value_usd * CASE WHEN u.up > u.down THEN 1000 ELSE 0.001 END,
             value_scaled = CASE WHEN u.up > u.down THEN 3 ELSE -3 END
         FROM unit u
         WHERE p.filer_cik = u.filer_cik AND p.period = u.period
           AND u.judged >= 3 AND greatest(u.up, u.down) * 2 > u.judged
           AND p.share_type = 'SH' AND p.put_call IS NULL AND p.shares > 0 AND p.value_usd > 0
           AND NOT EXISTS (SELECT 1 FROM f13_price_sec ps
                           WHERE ps.security_key = p.security_key AND ps.period = p.period)
           AND NOT EXISTS (SELECT 1 FROM f13_price_iss pi
                           WHERE pi.issuer = split_part(p.security_key, '|', 1) AND pi.period = p.period);
         -- After that, a value per share still over five times off the median
         -- is a wrong share count as filed (63 million Apple shares worth $68
         -- million): marked, and left out of company totals and rankings.
         WITH med AS (
             SELECT p.filer_cik, p.period, p.security_key,
                    coalesce(ps.median, pi.median) AS median
             FROM f13_position p
             LEFT JOIN f13_price_sec ps ON ps.security_key = p.security_key AND ps.period = p.period
             LEFT JOIN f13_price_iss pi ON pi.issuer = split_part(p.security_key, '|', 1) AND pi.period = p.period
             WHERE p.share_type = 'SH' AND p.put_call IS NULL AND p.shares > 0
         )
         UPDATE f13_position p SET shares_suspect = true
         FROM med pr
         WHERE p.filer_cik = pr.filer_cik AND p.period = pr.period AND p.security_key = pr.security_key
           AND pr.median > 0
           AND (p.value_usd / p.shares < pr.median / 5 OR p.value_usd / p.shares > pr.median * 5);
         TRUNCATE f13_implied_price;
         INSERT INTO f13_implied_price (issuer_cik, period, median_price, managers)
         SELECT issuer_cik, period,
                percentile_cont(0.5) WITHIN GROUP (ORDER BY value_usd / shares),
                count(*)::int
         FROM f13_position
         WHERE issuer_cik IS NOT NULL AND share_type = 'SH' AND put_call IS NULL
           AND NOT shares_suspect AND shares > 0 AND value_usd > 0
         GROUP BY issuer_cik, period HAVING count(*) >= 5;
         INSERT INTO f13_period (period, managers, positions, value_usd)
         SELECT period, count(DISTINCT filer_cik), count(*), sum(value_usd)
         FROM f13_position GROUP BY period;
         INSERT INTO f13_manager (filer_cik, name, first_period, latest_period, latest_filed_on, positions, value_usd)
         WITH per AS (
             SELECT filer_cik, period, count(*) AS n, sum(value_usd) AS v
             FROM f13_position GROUP BY filer_cik, period
         ), latest AS (
             SELECT DISTINCT ON (filer_cik) filer_cik, period, n, v FROM per ORDER BY filer_cik, period DESC
         ), names AS (
             SELECT filer_cik, (array_agg(filer_name ORDER BY filed_on DESC, accession DESC))[1] AS name,
                    min(period) AS first_period, max(period) AS last_period, max(filed_on) AS filed_on
             FROM f13_filing GROUP BY filer_cik
         )
         SELECT n.filer_cik, n.name, n.first_period, coalesce(l.period, n.last_period), n.filed_on,
                coalesce(l.n, 0), coalesce(l.v, 0)
         FROM names n LEFT JOIN latest l USING (filer_cik);
         ANALYZE f13_position;",
    )?;
    let count = |tx: &mut postgres::Transaction, t: &str| -> Result<u64, StoreError> {
        Ok(tx
            .query_one(&format!("SELECT count(*) FROM {t}"), &[])?
            .get::<_, i64>(0) as u64)
    };
    let moves = crate::f13_moves::refresh(&mut tx, false)?;
    let report = F13BuildReport {
        compared_quarters: moves.quarters,
        positions: count(&mut tx, "f13_position")?,
        rescaled: tx
            .query_one(
                "SELECT count(*) FROM f13_position WHERE value_scaled <> 0",
                &[],
            )?
            .get::<_, i64>(0) as u64,
        suspect: tx
            .query_one(
                "SELECT count(*) FROM f13_position WHERE shares_suspect",
                &[],
            )?
            .get::<_, i64>(0) as u64,
        managers: count(&mut tx, "f13_manager")?,
        periods: count(&mut tx, "f13_period")?,
    };
    tx.commit()?;
    Ok(report)
}

/// Rebuilds the derived positions, managers and periods only for the
/// filings of `data_sets` (names as in `f13_data_set`): every manager and
/// quarter they touch, amendments of older quarters included. What other
/// managers filed is left as it is.
///
/// The unit fix and the suspect flag judge a position against the median
/// value per share of everyone who reported that security that quarter, so
/// the medians are worked out over all positions of the touched quarters
/// (earlier ones already put right), and only the touched positions are
/// changed. The result can differ slightly from a full rebuild (a median
/// over partly corrected values); `rebuild_positions` is the reference.
pub fn rebuild_positions_for(
    client: &mut Client,
    data_sets: &[String],
) -> Result<F13BuildReport, StoreError> {
    check_schema(client)?;
    let mut tx = client.transaction()?;
    tx.execute(
        "CREATE TEMP TABLE f13_touched ON COMMIT DROP AS
         SELECT DISTINCT filer_cik, period FROM f13_filing WHERE data_set = ANY($1)",
        &[&data_sets],
    )?;
    tx.batch_execute(
        "CREATE INDEX ON f13_touched (filer_cik, period);
         ANALYZE f13_touched;
         DELETE FROM f13_position p USING f13_touched t
         WHERE p.filer_cik = t.filer_cik AND p.period = t.period;
         CREATE TEMP TABLE f13_effective ON COMMIT DROP AS
         WITH reports AS (
             SELECT f.accession, f.filer_cik, f.period, f.filed_on, f.is_amendment, f.amendment_type
             FROM f13_filing f JOIN f13_touched t USING (filer_cik, period)
             WHERE f.report_type <> '13F NOTICE'
         ), base AS (
             SELECT DISTINCT ON (filer_cik, period) accession, filer_cik, period, filed_on
             FROM reports
             WHERE NOT is_amendment OR coalesce(amendment_type, '') <> 'NEW HOLDINGS'
             ORDER BY filer_cik, period, filed_on DESC, accession DESC
         )
         SELECT b.accession, b.filer_cik, b.period, b.filed_on, b.accession AS base, 0::bigint AS rk FROM base b
         UNION ALL
         SELECT r.accession, r.filer_cik, r.period, r.filed_on, b.accession,
                row_number() OVER (PARTITION BY r.filer_cik, r.period ORDER BY r.filed_on, r.accession)
         FROM reports r JOIN base b USING (filer_cik, period)
         WHERE r.is_amendment AND r.amendment_type = 'NEW HOLDINGS'
           AND (r.filed_on, r.accession) > (b.filed_on, b.accession);",
    )?;
    let positions = tx.execute(
        "INSERT INTO f13_position (filer_cik, period, security_key, issuer_cik, issuer_name, class_title,
                                   put_call, share_type, shares, value_usd, filed_on, accession)
         -- A NEW HOLDINGS amendment adds only securities not reported before
         -- (ADR 0012 addendum 7): a security already in the report it amends,
         -- or in an earlier amendment, keeps that earlier filing's lines; many
         -- such amendments repeat the whole report.
         WITH lines AS (
             -- The link: an override row where there is one, else the holding's
             -- own (what the f13_holding_link view says, without joining
             -- f13_holding to itself).
             SELECT e.filer_cik, e.period, e.filed_on, e.accession, e.rk,
                    CASE WHEN o.accession IS NULL THEN h.security_key ELSE o.security_key END AS security_key,
                    CASE WHEN o.accession IS NULL THEN h.issuer_cik ELSE o.issuer_cik END AS issuer_cik,
                    h.issuer_name, h.class_title, h.put_call, h.share_type, h.shares, h.value_usd
             FROM f13_effective e
             JOIN f13_holding h USING (accession)
             LEFT JOIN f13_link_override o ON o.accession = h.accession AND o.line = h.line
         ), first AS (
             SELECT filer_cik, period, security_key, min(rk) AS rk FROM lines GROUP BY 1, 2, 3
         )
         SELECT x.filer_cik, x.period, x.security_key, max(x.issuer_cik), min(x.issuer_name),
                min(x.class_title), min(x.put_call), min(x.share_type), sum(x.shares), sum(x.value_usd),
                max(x.filed_on), min(x.accession)
         FROM lines x JOIN first f USING (filer_cik, period, security_key, rk)
         GROUP BY x.filer_cik, x.period, x.security_key",
        &[],
    )?;
    tx.batch_execute(
        "CREATE TEMP TABLE f13_price_sec ON COMMIT DROP AS
         SELECT p.security_key, p.period,
                percentile_cont(0.5) WITHIN GROUP (ORDER BY p.value_usd / p.shares) AS median
         FROM f13_position p
         WHERE p.period IN (SELECT DISTINCT period FROM f13_touched)
           AND p.share_type = 'SH' AND p.put_call IS NULL AND p.shares > 0 AND p.value_usd > 0
         GROUP BY 1, 2 HAVING count(*) >= 5;
         ALTER TABLE f13_price_sec ADD PRIMARY KEY (security_key, period);
         ANALYZE f13_price_sec;
         CREATE TEMP TABLE f13_price_iss ON COMMIT DROP AS
         SELECT split_part(p.security_key, '|', 1) AS issuer, p.period,
                percentile_cont(0.5) WITHIN GROUP (ORDER BY p.value_usd / p.shares) AS median
         FROM f13_position p
         WHERE p.period IN (SELECT DISTINCT period FROM f13_touched)
           AND p.share_type = 'SH' AND p.put_call IS NULL AND p.shares > 0 AND p.value_usd > 0
         GROUP BY 1, 2 HAVING count(*) >= 5;
         ALTER TABLE f13_price_iss ADD PRIMARY KEY (issuer, period);
         ANALYZE f13_price_iss;
         -- A class whose own median is 1,000 times off the company's was mostly
         -- filed in the wrong unit: judge its lines by the company's median.
         UPDATE f13_price_sec s SET median = i.median
         FROM f13_price_iss i
         WHERE i.issuer = split_part(s.security_key, '|', 1) AND i.period = s.period AND i.median > 0
           AND (s.median BETWEEN i.median * 800 AND i.median * 1250
             OR s.median BETWEEN i.median / 1250 AND i.median / 800)
           AND split_part(s.security_key, '|', 2) !~ '(^(W EXP|RIGHT|RTS?\\M|WTS?\\M|NOTE|DEB|DBCV)|WARRANT|CONV\\M.*(NOTE|NT|DEB|BOND|BD))';
         WITH med AS (
             SELECT p.filer_cik, p.period, p.security_key,
                    coalesce(ps.median, pi.median) AS median
             FROM f13_position p
             JOIN f13_touched t ON t.filer_cik = p.filer_cik AND t.period = p.period
             LEFT JOIN f13_price_sec ps ON ps.security_key = p.security_key AND ps.period = p.period
             LEFT JOIN f13_price_iss pi ON pi.issuer = split_part(p.security_key, '|', 1) AND pi.period = p.period
             WHERE p.share_type = 'SH' AND p.put_call IS NULL AND p.shares > 0 AND p.value_usd > 0
         )
         UPDATE f13_position p
         SET value_usd = p.value_usd * CASE WHEN p.value_usd / p.shares < pr.median THEN 1000 ELSE 0.001 END,
             value_scaled = CASE WHEN p.value_usd / p.shares < pr.median THEN 3 ELSE -3 END
         FROM med pr
         WHERE p.filer_cik = pr.filer_cik AND p.period = pr.period AND p.security_key = pr.security_key
           AND pr.median > 0
           AND ((p.value_usd / p.shares BETWEEN pr.median / 3000 AND pr.median / 300)
             OR (p.value_usd / p.shares BETWEEN pr.median * 300 AND pr.median * 3000));
         -- Lines no median can judge follow the unit of the rest of the report.
         WITH unit AS (
             SELECT p.filer_cik, p.period,
                    count(*) FILTER (WHERE p.value_scaled = 3) AS up,
                    count(*) FILTER (WHERE p.value_scaled = -3) AS down, count(*) AS judged
             FROM f13_position p
             JOIN f13_touched t ON t.filer_cik = p.filer_cik AND t.period = p.period
             LEFT JOIN f13_price_sec ps ON ps.security_key = p.security_key AND ps.period = p.period
             LEFT JOIN f13_price_iss pi ON pi.issuer = split_part(p.security_key, '|', 1) AND pi.period = p.period
             WHERE p.share_type = 'SH' AND p.put_call IS NULL AND p.shares > 0 AND p.value_usd > 0
               AND coalesce(ps.median, pi.median) > 0
             GROUP BY 1, 2
         )
         UPDATE f13_position p
         SET value_usd = p.value_usd * CASE WHEN u.up > u.down THEN 1000 ELSE 0.001 END,
             value_scaled = CASE WHEN u.up > u.down THEN 3 ELSE -3 END
         FROM unit u
         WHERE p.filer_cik = u.filer_cik AND p.period = u.period
           AND u.judged >= 3 AND greatest(u.up, u.down) * 2 > u.judged
           AND p.share_type = 'SH' AND p.put_call IS NULL AND p.shares > 0 AND p.value_usd > 0
           AND NOT EXISTS (SELECT 1 FROM f13_price_sec ps
                           WHERE ps.security_key = p.security_key AND ps.period = p.period)
           AND NOT EXISTS (SELECT 1 FROM f13_price_iss pi
                           WHERE pi.issuer = split_part(p.security_key, '|', 1) AND pi.period = p.period);
         WITH med AS (
             SELECT p.filer_cik, p.period, p.security_key,
                    coalesce(ps.median, pi.median) AS median
             FROM f13_position p
             JOIN f13_touched t ON t.filer_cik = p.filer_cik AND t.period = p.period
             LEFT JOIN f13_price_sec ps ON ps.security_key = p.security_key AND ps.period = p.period
             LEFT JOIN f13_price_iss pi ON pi.issuer = split_part(p.security_key, '|', 1) AND pi.period = p.period
             WHERE p.share_type = 'SH' AND p.put_call IS NULL AND p.shares > 0
         )
         UPDATE f13_position p SET shares_suspect = true
         FROM med pr
         WHERE p.filer_cik = pr.filer_cik AND p.period = pr.period AND p.security_key = pr.security_key
           AND pr.median > 0
           AND (p.value_usd / p.shares < pr.median / 5 OR p.value_usd / p.shares > pr.median * 5);
         DELETE FROM f13_implied_price WHERE period IN (SELECT DISTINCT period FROM f13_touched);
         INSERT INTO f13_implied_price (issuer_cik, period, median_price, managers)
         SELECT issuer_cik, period,
                percentile_cont(0.5) WITHIN GROUP (ORDER BY value_usd / shares),
                count(*)::int
         FROM f13_position
         WHERE period IN (SELECT DISTINCT period FROM f13_touched)
           AND issuer_cik IS NOT NULL AND share_type = 'SH' AND put_call IS NULL
           AND NOT shares_suspect AND shares > 0 AND value_usd > 0
         GROUP BY issuer_cik, period HAVING count(*) >= 5;
         DELETE FROM f13_period WHERE period IN (SELECT DISTINCT period FROM f13_touched);
         DELETE FROM f13_event_period
          WHERE period IN (SELECT DISTINCT period FROM f13_touched)
             OR prev_period IN (SELECT DISTINCT period FROM f13_touched);
         INSERT INTO f13_period (period, managers, positions, value_usd)
         SELECT period, count(DISTINCT filer_cik), count(*), sum(value_usd)
         FROM f13_position WHERE period IN (SELECT DISTINCT period FROM f13_touched)
         GROUP BY period;
         DELETE FROM f13_manager WHERE filer_cik IN (SELECT DISTINCT filer_cik FROM f13_touched);
         INSERT INTO f13_manager (filer_cik, name, first_period, latest_period, latest_filed_on, positions, value_usd)
         WITH who AS (SELECT DISTINCT filer_cik FROM f13_touched),
         per AS (
             SELECT p.filer_cik, p.period, count(*) AS n, sum(p.value_usd) AS v
             FROM f13_position p JOIN who USING (filer_cik) GROUP BY p.filer_cik, p.period
         ), latest AS (
             SELECT DISTINCT ON (filer_cik) filer_cik, period, n, v FROM per ORDER BY filer_cik, period DESC
         ), names AS (
             SELECT f.filer_cik, (array_agg(f.filer_name ORDER BY f.filed_on DESC, f.accession DESC))[1] AS name,
                    min(f.period) AS first_period, max(f.period) AS last_period, max(f.filed_on) AS filed_on
             FROM f13_filing f JOIN who USING (filer_cik) GROUP BY f.filer_cik
         )
         SELECT n.filer_cik, n.name, n.first_period, coalesce(l.period, n.last_period), n.filed_on,
                coalesce(l.n, 0), coalesce(l.v, 0)
         FROM names n LEFT JOIN latest l USING (filer_cik);",
    )?;
    let count = |tx: &mut postgres::Transaction, sql: &str| -> Result<u64, StoreError> {
        Ok(tx.query_one(sql, &[])?.get::<_, i64>(0) as u64)
    };
    let moves = crate::f13_moves::refresh(&mut tx, true)?;
    let report = F13BuildReport {
        compared_quarters: moves.quarters,
        positions,
        managers: count(&mut tx, "SELECT count(DISTINCT filer_cik) FROM f13_touched")?,
        periods: count(&mut tx, "SELECT count(DISTINCT period) FROM f13_touched")?,
        rescaled: count(
            &mut tx,
            "SELECT count(*) FROM f13_position p JOIN f13_touched t USING (filer_cik, period) WHERE p.value_scaled <> 0",
        )?,
        suspect: count(
            &mut tx,
            "SELECT count(*) FROM f13_position p JOIN f13_touched t USING (filer_cik, period) WHERE p.shares_suspect",
        )?,
    };
    tx.commit()?;
    Ok(report)
}

// ---------------------------------------------------------------------------
// Reading

/// The quarters with holdings: (period, managers, positions, value), newest
/// first.
pub fn f13_periods(client: &mut Client) -> Result<Vec<(String, i32, i32, f64)>, StoreError> {
    check_schema(client)?;
    Ok(client
        .query(
            "SELECT period::text, managers, positions, value_usd FROM f13_period ORDER BY period DESC",
            &[],
        )?
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2), r.get(3)))
        .collect())
}

/// The newest quarter that most managers have reported (at least half as
/// many as the best-covered quarter): the newest data set may still be
/// arriving.
pub fn latest_complete_period(client: &mut Client) -> Result<Option<String>, StoreError> {
    let periods = f13_periods(client)?;
    let most = periods.iter().map(|p| p.1).max().unwrap_or(0);
    Ok(periods.into_iter().find(|p| p.1 * 2 >= most).map(|p| p.0))
}

#[derive(Debug, Clone, PartialEq)]
pub struct PositionRow {
    pub issuer_cik: Option<i64>,
    pub issuer_name: String,
    pub class_title: String,
    pub put_call: Option<String>,
    pub share_type: String,
    pub shares: f64,
    pub value_usd: f64,
    /// In the manager's previous quarter; `None` = not held then.
    pub prev_shares: Option<f64>,
    pub prev_value_usd: Option<f64>,
    /// Shares held as a percent of the company's shares outstanding at that
    /// quarter end (shares, not options; when the count is known).
    pub pct_of_company: Option<f64>,
    /// The share count as filed cannot be right (value per share far off
    /// what other managers reported).
    pub shares_suspect: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ManagerHoldings {
    pub filer_cik: i64,
    pub name: String,
    pub period: String,
    pub prev_period: Option<String>,
    pub filed_on: String,
    pub accession: String,
    pub positions: i64,
    pub value_usd: f64,
    pub periods: Vec<(String, i64, f64)>,
    /// Largest first, then the ones sold out (held last quarter, not now).
    pub rows: Vec<PositionRow>,
}

/// A manager's holdings in `period` (default: their latest), largest
/// first, at most `limit`, each against their previous quarter; then up to
/// `limit` positions sold out since.
pub fn manager_holdings(
    client: &mut Client,
    filer_cik: i64,
    period: Option<&str>,
    limit: i64,
) -> Result<Option<ManagerHoldings>, StoreError> {
    check_schema(client)?;
    let Some(m) = client.query_opt(
        "SELECT name FROM f13_manager WHERE filer_cik = $1",
        &[&filer_cik],
    )?
    else {
        return Ok(None);
    };
    let name: String = m.get(0);
    let periods: Vec<(String, i64, f64)> = client
        .query(
            "SELECT period::text, count(*), sum(value_usd) FROM f13_position WHERE filer_cik = $1
             GROUP BY period ORDER BY period DESC",
            &[&filer_cik],
        )?
        .iter()
        .map(|r| (r.get(0), r.get(1), r.get(2)))
        .collect();
    let chosen = match period {
        Some(p) => periods.iter().find(|x| x.0 == p),
        None => periods.first(),
    };
    let Some((period, positions, value)) = chosen.cloned() else {
        return Ok(None);
    };
    let prev = periods.iter().find(|x| x.0 < period).map(|x| x.0.clone());
    let head = client.query_one(
        "SELECT max(filed_on)::text, min(accession) FROM f13_position WHERE filer_cik = $1 AND period = $2::text::date",
        &[&filer_cik, &period],
    )?;
    let row = |r: &postgres::Row| PositionRow {
        issuer_cik: r.get(0),
        issuer_name: r.get(1),
        class_title: r.get(2),
        put_call: r.get(3),
        share_type: r.get(4),
        shares: r.get(5),
        value_usd: r.get(6),
        prev_shares: r.get(7),
        prev_value_usd: r.get(8),
        shares_suspect: r.get(10),
        pct_of_company: {
            let out: Option<f64> = r.get::<_, Option<f64>>(9).filter(|_| !r.get::<_, bool>(10));
            let held: f64 = r.get(5);
            let shares_only =
                r.get::<_, Option<String>>(3).is_none() && r.get::<_, String>(4) == "SH";
            out.filter(|o| *o > 0.0 && shares_only && held > 0.0)
                .map(|o| held / o * 100.0)
        },
    };
    let mut rows: Vec<PositionRow> = client
        .query(
            "SELECT p.issuer_cik, p.issuer_name, p.class_title, p.put_call, p.share_type, p.shares, p.value_usd,
                    q.shares, q.value_usd, o.shares, p.shares_suspect
             FROM f13_position p
             LEFT JOIN f13_position q ON q.filer_cik = p.filer_cik AND q.period = $3::text::date
                                     AND q.security_key = p.security_key
             LEFT JOIN issuer_shares o ON o.issuer_cik = p.issuer_cik AND o.period = p.period
             WHERE p.filer_cik = $1 AND p.period = $2::text::date
             ORDER BY p.value_usd DESC, p.security_key LIMIT $4",
            &[&filer_cik, &period, &prev, &limit],
        )?
        .iter()
        .map(row)
        .collect();
    if let Some(prev) = &prev {
        rows.extend(
            client
                .query(
                    "SELECT q.issuer_cik, q.issuer_name, q.class_title, q.put_call, q.share_type, 0::float8, 0::float8,
                            q.shares, q.value_usd, NULL::float8, q.shares_suspect
                     FROM f13_position q
                     WHERE q.filer_cik = $1 AND q.period = $3::text::date
                       AND NOT EXISTS (SELECT 1 FROM f13_position p WHERE p.filer_cik = q.filer_cik
                                       AND p.period = $2::text::date AND p.security_key = q.security_key)
                     ORDER BY q.value_usd DESC, q.security_key LIMIT $4",
                    &[&filer_cik, &period, prev, &limit],
                )?
                .iter()
                .map(row),
        );
    }
    Ok(Some(ManagerHoldings {
        filer_cik,
        name,
        period,
        prev_period: prev,
        filed_on: head.get(0),
        accession: head.get(1),
        positions,
        value_usd: value,
        periods,
        rows,
    }))
}

#[derive(Debug, Clone, PartialEq)]
pub struct HolderRow {
    pub filer_cik: i64,
    pub name: String,
    pub shares: f64,
    pub value_usd: f64,
    pub prev_shares: Option<f64>,
    pub filed_on: String,
    pub accession: String,
    /// The report names the managers each line is for (a combination
    /// report): see `family_view`.
    pub has_members: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompanyHolders {
    pub issuer_cik: i64,
    pub period: String,
    pub prev_period: Option<String>,
    pub holders: i64,
    pub shares: f64,
    pub value_usd: f64,
    /// Every quarter, oldest first.
    pub history: Vec<HolderQuarter>,
    /// The company's shares outstanding at `period`, when known.
    pub outstanding: Option<Outstanding>,
    /// Largest holders first (shares, not options), at most `limit`.
    pub rows: Vec<HolderRow>,
    /// Managers that held it last quarter and not now: how many.
    pub sold_out: i64,
    /// Managers that hold it now and did not last quarter: how many.
    pub new_holders: i64,
    /// Positions left out because their share count as filed cannot be right.
    pub left_out: i64,
}

/// One quarter of a company's 13F holders.
#[derive(Debug, Clone, PartialEq)]
pub struct HolderQuarter {
    pub period: String,
    pub holders: i64,
    pub shares: f64,
    pub value_usd: f64,
    /// Shares outstanding at that quarter end, when known.
    pub outstanding: Option<f64>,
}

/// A company's shares outstanding, with where the count comes from.
#[derive(Debug, Clone, PartialEq)]
pub struct Outstanding {
    pub shares: f64,
    /// The date the count is as of (a cover page is often dated weeks after
    /// the quarter end; an annual filer's can be months before).
    pub as_of: String,
    pub concept: String,
    pub accession: String,
}

/// Who held a company's shares at a quarter end (default: the latest
/// complete quarter), summed over its share classes, options left out.
pub fn company_holders(
    client: &mut Client,
    issuer_cik: i64,
    period: Option<&str>,
    limit: i64,
) -> Result<Option<CompanyHolders>, StoreError> {
    check_schema(client)?;
    let history: Vec<HolderQuarter> = client
        .query(
            "SELECT p.period::text, count(DISTINCT p.filer_cik), sum(p.shares), sum(p.value_usd), max(o.shares)
             FROM f13_position p
             LEFT JOIN issuer_shares o ON o.issuer_cik = p.issuer_cik AND o.period = p.period
             WHERE p.issuer_cik = $1 AND p.put_call IS NULL AND p.share_type = 'SH' AND NOT p.shares_suspect
             GROUP BY p.period ORDER BY p.period",
            &[&issuer_cik],
        )?
        .iter()
        .map(|r| HolderQuarter {
            period: r.get(0),
            holders: r.get(1),
            shares: r.get(2),
            value_usd: r.get(3),
            outstanding: r.get(4),
        })
        .collect();
    if history.is_empty() {
        return Ok(None);
    }
    let period = match period {
        Some(p) => p.to_string(),
        None => match latest_complete_period(client)? {
            Some(p) if history.iter().any(|h| h.period == p) => p,
            _ => history.last().map(|h| h.period.clone()).unwrap_or_default(),
        },
    };
    let Some(now) = history.iter().find(|h| h.period == period).cloned() else {
        return Ok(None);
    };
    let prev = history
        .iter()
        .rev()
        .find(|h| h.period < period)
        .map(|h| h.period.clone());
    let outstanding = client
        .query_opt(
            "SELECT shares, as_of::text, concept, accession FROM issuer_shares
             WHERE issuer_cik = $1 AND period = $2::text::date",
            &[&issuer_cik, &period],
        )?
        .map(|r| Outstanding {
            shares: r.get(0),
            as_of: r.get(1),
            concept: r.get(2),
            accession: r.get(3),
        });
    // None: no earlier quarter (NULL, not an empty date).
    let p_prev = prev.clone();
    let rows = client
        .query(
            "WITH now AS (
                 SELECT p.filer_cik, sum(p.shares) AS shares, sum(p.value_usd) AS value,
                        max(p.filed_on)::text AS filed_on, min(p.accession) AS accession
                 FROM f13_position p
                 WHERE p.issuer_cik = $1 AND p.period = $2::text::date AND p.put_call IS NULL AND p.share_type = 'SH'
                   AND NOT p.shares_suspect
                 GROUP BY p.filer_cik
             ), before AS (
                 SELECT q.filer_cik, sum(q.shares) AS shares
                 FROM f13_position q
                 WHERE q.issuer_cik = $1 AND q.period = $3::text::date AND q.put_call IS NULL AND q.share_type = 'SH'
                   AND NOT q.shares_suspect
                 GROUP BY q.filer_cik
             )
             SELECT n.filer_cik, m.name, n.shares, n.value, b.shares, n.filed_on, n.accession,
                    EXISTS (SELECT 1 FROM f13_holding_member x WHERE x.accession = n.accession)
             FROM now n JOIN f13_manager m USING (filer_cik) LEFT JOIN before b USING (filer_cik)
             ORDER BY n.shares DESC, n.filer_cik LIMIT $4",
            &[&issuer_cik, &period, &p_prev, &limit],
        )?
        .iter()
        .map(|r| HolderRow {
            filer_cik: r.get(0),
            name: r.get(1),
            shares: r.get(2),
            value_usd: r.get(3),
            prev_shares: r.get(4),
            filed_on: r.get(5),
            accession: r.get(6),
            has_members: r.get(7),
        })
        .collect();
    let (new_holders, sold_out) = if prev.is_some() {
        let r = client.query_one(
            "WITH a AS (SELECT DISTINCT filer_cik FROM f13_position WHERE issuer_cik = $1 AND period = $2::text::date
                          AND put_call IS NULL AND share_type = 'SH' AND NOT shares_suspect),
                  b AS (SELECT DISTINCT filer_cik FROM f13_position WHERE issuer_cik = $1 AND period = $3::text::date
                          AND put_call IS NULL AND share_type = 'SH' AND NOT shares_suspect)
             SELECT (SELECT count(*) FROM a WHERE filer_cik NOT IN (SELECT filer_cik FROM b)),
                    (SELECT count(*) FROM b WHERE filer_cik NOT IN (SELECT filer_cik FROM a))",
            &[&issuer_cik, &period, &p_prev],
        )?;
        (r.get(0), r.get(1))
    } else {
        (0, 0)
    };
    let left_out: i64 = client
        .query_one(
            "SELECT count(*) FROM f13_position WHERE issuer_cik = $1 AND period = $2::text::date AND shares_suspect",
            &[&issuer_cik, &period],
        )?
        .get(0);
    Ok(Some(CompanyHolders {
        left_out,
        issuer_cik,
        period,
        prev_period: prev,
        holders: now.holders,
        shares: now.shares,
        value_usd: now.value_usd,
        history,
        outstanding,
        rows,
        sold_out,
        new_holders,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn former_names_link_without_overriding_current_ones() {
        let mut names: HashMap<String, Option<i64>> = HashMap::new();
        names.insert(issuer_key("Meta Platforms Inc"), Some(1));
        names.insert(issuer_key("Current Name Corp"), Some(2));
        let known: HashSet<i64> = [1, 2, 3, 4].into_iter().collect();
        let trusts: HashSet<i64> = [4].into_iter().collect();
        let aliases = vec![
            (1, "Facebook Inc".to_string()),
            (3, "Current Name Corp".to_string()), // current name of 2: kept
            (1, "Shared Old Name Inc".to_string()),
            (3, "Shared Old Name Inc".to_string()), // two companies: ambiguous
            (4, "Trust Old Name".to_string()),      // trust: skipped
            (9, "Unknown Old Name".to_string()),    // not a known company
        ];
        add_alias_keys(&mut names, &aliases, &known, &trusts);
        assert_eq!(names[&issuer_key("Facebook Inc")], Some(1));
        assert_eq!(names[&issuer_key("Current Name Corp")], Some(2));
        assert_eq!(names[&issuer_key("Shared Old Name Inc")], None);
        assert!(!names.contains_key(&issuer_key("Trust Old Name")));
        assert!(!names.contains_key(&issuer_key("Unknown Old Name")));
    }

    fn holding(cusip: &str, name: &str) -> Holding {
        Holding {
            accession: "a".into(),
            cusip: cusip.into(),
            issuer_name: name.into(),
            class_title: "COM".into(),
            figi: None,
            put_call: None,
            share_type: "SH".into(),
            shares: 1.0,
            value: 1.0,
            voting_sole: 0.0,
            voting_shared: 0.0,
            voting_none: 0.0,
            rows: 1,
        }
    }

    #[test]
    fn state_suffixes_and_trust_names() {
        assert_eq!(
            strip_state_suffix("CITIZENS FINANCIAL GROUP INC/RI"),
            "CITIZENS FINANCIAL GROUP INC"
        );
        assert_eq!(
            strip_state_suffix("BANK OF AMERICA CORP /DE/"),
            "BANK OF AMERICA CORP"
        );
        assert_eq!(strip_state_suffix("AC/DC HOLDINGS"), "AC/DC HOLDINGS");
        assert_eq!(strip_state_suffix("3M CO"), "3M CO");
        assert_eq!(
            strip_state_suffix("THOMSON REUTERS CORP /CAN/"),
            "THOMSON REUTERS CORP"
        );
        assert_eq!(
            issuer_key("CITIZENS FINL GROUP INC"),
            issuer_key("Citizens Financial Group Inc/RI")
        );
        assert_eq!(
            issuer_key("HUNT J B TRANS SVCS INC"),
            issuer_key("HUNT J B TRANSPORT SERVICES INC")
        );
        assert_eq!(issuer_key("3M CO"), "3M");
        assert!(fund_trust_name("iShares Trust") && fund_trust_name("VANGUARD INDEX FUNDS"));
        assert!(!fund_trust_name("Brookfield Corp") && !fund_trust_name("BANK OF MONTREAL"));
    }

    #[test]
    fn preferred_share_issuers_are_not_fund_trusts() {
        for name in [
            "HUNTINGTON BANCSHARES INC /MD/",
            "First Citizens BancShares Inc /DE/",
            "Vornado Realty Trust",
            "Pebblebrook Hotel Trust",
            "DIGITAL REALTY TRUST, INC.",
            "Arbor Realty Tr.",
            "TrustCo Bank Corp",
            "CO2 Energy Transition Corp.",
            "Brookfield Corp /ON/",
            "Bank of Montreal",
            "Invesco Ltd.",
        ] {
            assert!(!fund_trust_name(name), "{name}");
        }
    }

    #[test]
    fn reviewed_name_book_keeps_its_existing_exclusions() {
        for name in [
            "Huntington Bancshares",
            "Vornado Realty Trust",
            "Pebblebrook Hotel Trust",
        ] {
            assert!(reviewed_name_book_exclusion(name), "{name}");
        }
        assert!(!reviewed_name_book_exclusion("Bank of Montreal"));
    }

    #[test]
    fn multi_fund_names_stay_excluded() {
        for name in [
            "iShares Trust",
            "Vanguard Index Funds",
            "SPDR Series Trust",
            "Dimensional ETF Trust",
            "VanEck",
            "Invesco",
            "Invesco Exchange-Traded Fund Trust II",
            "Schwab Strategic Trust",
            "VS Trust",
            "ProShares Trust II",
            "Example Realty Trust ETFs",
            "Example Tr",
        ] {
            assert!(fund_trust_name(name), "{name}");
        }
    }

    #[test]
    fn issuer_keys_meet_across_spellings() {
        assert_eq!(
            issuer_key("BANK OF AMERICA CORP /DE/"),
            issuer_key("BANK AMER CORP")
        );
        assert_eq!(
            issuer_key("Procter & Gamble Co"),
            issuer_key("PROCTER AND GAMBLE CO")
        );
        assert_eq!(
            issuer_key("BERKSHIRE HATHAWAY INC DEL"),
            issuer_key("Berkshire Hathaway Inc")
        );
        assert_eq!(
            issuer_key("UNITEDHEALTH GROUP INC"),
            issuer_key("UnitedHealth Group Incorporated")
        );
        assert_eq!(issuer_key("Apple Inc."), "APPLE");
        assert_ne!(
            issuer_key("APPLE HOSPITALITY REIT INC"),
            issuer_key("APPLE INC")
        );
        assert_eq!(issuer_key("THE CO INC"), "");
        assert_eq!(
            issuer_key("DEUTSCHE BANK AKTIENGESELLSCHAFT"),
            issuer_key("Deutsche Bank AG")
        );
        assert_eq!(
            issuer_key("ASML HOLDING N.V."),
            issuer_key("ASML HOLDING NV")
        );
        assert_eq!(
            issuer_key("Anheuser-Busch InBev S.A."),
            issuer_key("ANHEUSER BUSCH INBEV SA")
        );
        assert_eq!(
            issuer_key("Enterprise Products Partners L.P."),
            issuer_key("ENTERPRISE PRODUCTS PARTNERS LP")
        );
    }

    #[test]
    fn resolve_form_key_is_order_independent_and_resolves_reorgs() {
        let sec: HashSet<i64> = [2115436, 1757898, 1655888, 1823945].into_iter().collect();
        // STERIS: old CIKs filed in 2015 and 2019; new CIK filed in 2019 (old name)
        // and 2026 (new name). Regardless of row order, the active 2026 CIK wins.
        let steris_a = vec![
            (815065, 16742),
            (1624899, 17984),
            (1757898, 17984),
            (1757898, 20797),
        ];
        let steris_b = vec![(1757898, 20797), (1624899, 17984), (815065, 16742)];
        assert_eq!(resolve_form_key(&steris_a, &sec), Some(1757898));
        assert_eq!(resolve_form_key(&steris_b, &sec), Some(1757898));
        // Exxon Mobil: holding-company reorganization within 730 days; only the new
        // CIK is listed in sec_company.
        let xom = vec![(34088, 20641), (2115436, 20787)];
        assert_eq!(resolve_form_key(&xom, &sec), Some(2115436));
        // Blue Owl Capital: two distinct listed companies (OBDC and OWL) both in
        // sec_company stay ambiguous.
        let owl = vec![(1655888, 20784), (1823945, 20794)];
        assert_eq!(resolve_form_key(&owl, &sec), None);
    }

    #[test]
    fn a_name_few_filers_wrote_does_not_link_the_cusip() {
        let names: HashMap<String, Option<i64>> = [(issuer_key("Blackstone Inc"), Some(1393818))]
            .into_iter()
            .collect();
        let mut hs: Vec<Holding> = (0..500)
            .map(|_| holding("82509L107", "SHOPIFY INC"))
            .collect();
        hs.push(holding("82509L107", "BLACKSTONE INC"));
        hs.push(holding("82509L107", "BLACKSTONE INC"));
        hs.extend((0..30).map(|_| holding("09260D107", "BLACKSTONE INC")));
        let links = link_holdings(&hs, &names);
        assert!(
            links[..502].iter().all(|l| l.is_none()),
            "a name 0.4% of filers wrote does not decide"
        );
        assert!(links[502..].iter().all(|l| *l == Some(1393818)));
        // A rarer full name links a company no other CUSIP took.
        let names2: HashMap<String, Option<i64>> =
            [(issuer_key("Applied Materials Inc"), Some(6951))]
                .into_iter()
                .collect();
        let mut hs: Vec<Holding> = (0..40)
            .map(|_| holding("038222105", "APPLIED MATLZ INC"))
            .collect();
        hs.push(holding("038222105", "APPLIED MATERIALS INC"));
        assert!(link_holdings(&hs, &names2).iter().all(|l| *l == Some(6951)));
        // With a fifth of the votes it may.
        let mut hs: Vec<Holding> = (0..8)
            .map(|_| holding("09260D107", "BLACKSTONE GROUP"))
            .collect();
        hs.extend((0..2).map(|_| holding("09260D107", "BLACKSTONE INC")));
        assert!(link_holdings(&hs, &names)
            .iter()
            .all(|l| *l == Some(1393818)));
    }

    #[test]
    fn a_company_far_smaller_than_the_holdings_is_refused() {
        let names: HashMap<String, Option<i64>> = [(issuer_key("Small Thing Corp"), Some(77))]
            .into_iter()
            .collect();
        let mut hs: Vec<Holding> = (0..10)
            .map(|_| {
                let mut h = holding("ZZZZZZ101", "SMALL THING CORP");
                h.shares = 1_000_000.0;
                h
            })
            .collect();
        // 10 M shares held: fine for a company of 5 M (lent shares), not of 1 M.
        let d = |s: &str| s.parse::<Date>().unwrap();
        let count = |n: f64| ShareCounts::from([(77, BTreeMap::from([(d("2026-09-30"), n)]))]);
        let fine = count(5_000_000.0);
        assert!(link_holdings_checked(&hs, &names, &fine, &HashMap::new())
            .iter()
            .all(|l| *l == Some(77)));
        let small = count(1_000_000.0);
        assert!(link_holdings_checked(&hs, &names, &small, &HashMap::new())
            .iter()
            .all(|l| l.is_none()));
        // One report of more shares than the company has is left out of the sum.
        let mut one_bad: Vec<Holding> = hs[..2].to_vec();
        one_bad[1].shares = 50_000_000.0;
        assert!(
            link_holdings_checked(&one_bad, &names, &small, &HashMap::new())
                .iter()
                .all(|l| *l == Some(77))
        );
        hs.truncate(1);
        assert_eq!(
            link_holdings(&hs, &names),
            [Some(77)],
            "unknown size: no check"
        );
    }

    #[test]
    fn the_size_check_looks_at_one_quarter_and_its_own_share_count() {
        let names = HashMap::from([(issuer_key("Late Reports Inc"), Some(77))]);
        let d = |s: &str| s.parse::<Date>().unwrap();
        let hold = |accession: &str, shares: f64| {
            let mut h = holding("ZZZZZZ101", "LATE REPORTS INC");
            h.accession = accession.into();
            h.shares = shares;
            h
        };
        // Two reports of the main quarter, one late report each of three others.
        let hs = [
            hold("a", 50.0),
            hold("b", 50.0),
            hold("c", 90.0),
            hold("d", 90.0),
            hold("e", 90.0),
        ];
        let quarters = HashMap::from([
            ("a", d("2021-03-31")),
            ("b", d("2021-03-31")),
            ("c", d("2020-12-31")),
            ("d", d("2020-09-30")),
            ("e", d("2020-06-30")),
        ]);
        let linked = |counts: &ShareCounts, quarters: &HashMap<&str, Date>| {
            link_holdings_checked(&hs, &names, counts, quarters)
                .iter()
                .all(|l| *l == Some(77))
        };
        let counts = ShareCounts::from([(77, BTreeMap::from([(d("2021-03-31"), 100.0)]))]);
        assert!(linked(&counts, &quarters));
        assert!(
            !linked(&counts, &HashMap::new()),
            "added up they are 3.7 times"
        );
        // A reverse split later on does not shrink the company back then ...
        let mut split = counts.clone();
        split
            .get_mut(&77)
            .unwrap()
            .insert(d("2021-09-30"), 60.0 / 8.0);
        assert!(linked(&split, &quarters));
        // ... nor does a split make it too small for what was held before ...
        let grown = ShareCounts::from([(
            77,
            BTreeMap::from([(d("2021-03-31"), 10.0), (d("2021-09-30"), 100.0)]),
        )]);
        assert!(linked(&grown, &quarters));
        // ... and too many shares within the one quarter still refuse it.
        let small = ShareCounts::from([(
            77,
            BTreeMap::from([(d("2020-12-31"), 60.0), (d("2021-03-31"), 50.0)]),
        )]);
        let many = HashMap::from([("a", 1), ("b", 1), ("c", 1), ("d", 1), ("e", 1)])
            .into_keys()
            .map(|a| (a, d("2021-03-31")))
            .collect();
        let bigger: Vec<Holding> = hs.iter().map(|h| hold(&h.accession, 45.0)).collect();
        assert!(link_holdings_checked(&bigger, &names, &small, &many)
            .iter()
            .all(|l| l.is_none()));
        // A name only some filers wrote is still judged on every quarter.
        let mut trust = hs.to_vec();
        for h in &mut trust[1..4] {
            h.issuer_name = "LATE REPORTS ETF TRUST".into();
        }
        assert!(link_holdings_checked(&trust, &names, &counts, &quarters)
            .iter()
            .all(|l| l.is_none()));
        // A link the passes before found is kept: a successor that now has the
        // name fits the main quarter, but the predecessor already holds them.
        let both = HashMap::from([
            (issuer_key("Late Reports Inc"), Some(77)),
            (issuer_key("Late Reports Holdings Old"), Some(5)),
        ]);
        let mut mixed = hs.to_vec();
        for h in &mut mixed[..2] {
            h.issuer_name = "LATE REPORTS HOLDINGS OLD".into();
        }
        assert!(link_holdings_checked(&mixed, &both, &counts, &quarters)
            .iter()
            .all(|l| *l == Some(5)));
    }

    #[test]
    fn holdings_link_by_the_name_most_filers_wrote() {
        let names: HashMap<String, Option<i64>> = [
            (issuer_key("Apple Inc"), Some(320193)),
            (issuer_key("Same Name Corp"), None),
        ]
        .into_iter()
        .collect();
        let hs = vec![
            holding("037833100", "APPLE INC"),
            holding("037833100", "APPLE COMPUTER"),
            holding("037833AB6", "APPL INC NOTE"),
            holding("999999109", "SAME NAME CORP"),
            holding("12", "SHORT"),
        ];
        let links = link_holdings(&hs, &names);
        assert_eq!(
            links,
            [Some(320193), Some(320193), Some(320193), None, None]
        );
        assert_eq!(security_key(&hs[0], links[0]), "c320193|COM||SH");
        assert_eq!(security_key(&hs[3], None), "nNAMESAME|COM||SH");
    }
}
