//! Names and tickers found on a web page, matched against the people index
//! (the browser extension's "find on this page"). Only clear matches are
//! returned: a name that fits several investors, or none, is left out, since
//! a wrong label on a stranger's page is worse than a missing one.

use postgres::Client;

use oe_core::text::{name_alternatives, name_tokens};

use crate::people::{candidates, fill, group_by_investor, hydrate_investors, PersonCard};
use crate::StoreError;

/// Most names and tickers looked at in one call.
pub const MAX_CANDIDATES: usize = 300;
/// A name with more candidate keys than this is ambiguous without a lookup.
const MAX_KEYS_PER_NAME: usize = 10;
/// Most full person cards built in one call.
const MAX_CARDS: usize = 40;

/// A company whose ticker was written on the page.
#[derive(Debug, Clone, PartialEq)]
pub struct CompanyMatch {
    pub ticker: String,
    pub cik: i64,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PageMatches {
    /// The page's text and the one investor it names.
    pub people: Vec<(String, PersonCard)>,
    pub companies: Vec<CompanyMatch>,
}

/// The query words of a page name (full words only), or `None` when it has
/// fewer than two: one word is too weak a hint to label a stranger.
fn page_words(name: &str) -> Option<Vec<String>> {
    let q = name_tokens(name);
    let words: Vec<String> = q.into_iter().filter(|t| t.chars().count() > 1).collect();
    (words.len() >= 2).then_some(words)
}

pub fn match_page(
    client: &mut Client,
    names: &[String],
    tickers: &[String],
) -> Result<PageMatches, StoreError> {
    crate::db::check_schema(client)?;
    let names = &names[..names.len().min(MAX_CANDIDATES)];
    let tickers = &tickers[..tickers.len().min(MAX_CANDIDATES)];
    Ok(PageMatches {
        people: match_people(client, names)?,
        companies: match_tickers(client, tickers)?,
    })
}

fn match_people(
    client: &mut Client,
    names: &[String],
) -> Result<Vec<(String, PersonCard)>, StoreError> {
    // One query finds, for every name, the index candidates that hold a token
    // of each of its words (a nickname counts as its first name).
    let mut idx: Vec<i32> = Vec::new();
    let mut tokens: Vec<String> = Vec::new();
    let mut groups: Vec<i32> = Vec::new();
    let mut need: Vec<i32> = Vec::new();
    let mut words_of: Vec<Option<Vec<String>>> = Vec::with_capacity(names.len());
    for (i, name) in names.iter().enumerate() {
        let words = page_words(name);
        if let Some(ws) = &words {
            for (g, w) in ws.iter().enumerate() {
                for alt in name_alternatives(w) {
                    idx.push(i as i32);
                    tokens.push(alt);
                    groups.push(g as i32);
                    need.push(ws.len() as i32);
                }
            }
        }
        words_of.push(words);
    }
    if idx.is_empty() {
        return Ok(Vec::new());
    }
    let rows = client.query(
        "SELECT k.idx, count(*)
         FROM (
             SELECT w.idx AS idx, t.candidate_key
             FROM people_token t
             JOIN unnest($1::int4[], $2::text[], $3::int4[], $4::int4[])
                  AS w(idx, token, grp, need) ON t.token = w.token
             GROUP BY w.idx, w.need, t.candidate_key
             HAVING count(DISTINCT w.grp) = w.need
         ) k
         GROUP BY k.idx",
        &[&idx, &tokens, &groups, &need],
    )?;
    let mut out = Vec::new();
    let mut seen_text: Vec<String> = Vec::new();
    for r in rows {
        let i = r.get::<_, i32>(0) as usize;
        let keys = r.get::<_, i64>(1) as usize;
        if keys == 0 || keys > MAX_KEYS_PER_NAME || out.len() >= MAX_CARDS {
            continue;
        }
        let name = &names[i];
        if seen_text.contains(name) {
            continue;
        }
        let Some(words) = words_of[i].as_ref() else {
            continue;
        };
        let raw = candidates(client, words)?;
        let mut found = group_by_investor(client, raw)?;
        if found.len() != 1 {
            continue;
        }
        hydrate_investors(client, &mut found)?;
        let mut card = found.remove(0);
        fill(client, &mut card)?;
        seen_text.push(name.clone());
        out.push((name.clone(), card));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

fn match_tickers(client: &mut Client, tickers: &[String]) -> Result<Vec<CompanyMatch>, StoreError> {
    let upper: Vec<String> = tickers
        .iter()
        .map(|t| t.trim().to_uppercase())
        .filter(|t| !t.is_empty() && t.len() <= 10)
        .collect();
    if upper.is_empty() {
        return Ok(Vec::new());
    }
    // A ticker that belongs to two companies is ambiguous and left out.
    let rows = client.query(
        "SELECT upper(ticker), min(cik), min(name), count(DISTINCT cik)
         FROM issuer_directory
         WHERE upper(ticker) = ANY($1)
         GROUP BY upper(ticker)
         HAVING count(DISTINCT cik) = 1
         ORDER BY 1",
        &[&upper],
    )?;
    Ok(rows
        .iter()
        .map(|r| CompanyMatch {
            ticker: r.get(0),
            cik: r.get(1),
            name: r.get::<_, Option<String>>(2).unwrap_or_default(),
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_word_or_initials_never_label_a_name() {
        assert!(page_words("Musk").is_none());
        assert!(page_words("E. M.").is_none());
        assert_eq!(page_words("Elon Musk").unwrap(), vec!["ELON", "MUSK"]);
        assert_eq!(page_words("Nancy P. Pelosi").unwrap().len(), 2);
    }
}
