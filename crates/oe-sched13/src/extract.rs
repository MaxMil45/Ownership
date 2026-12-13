//! Extractor E1 of `research.sc13d_text@1` (`research/specs/sc13d_text.v1.md`):
//! rules that read the fields of a pre-XML Schedule 13D from the plain text
//! that [`crate::text::read_submission`] gives. Built on the dev split only.
//!
//! * Cover pages: the region before the first `Item 1` heading. Row 13 ("percent
//!   of class represented by amount in row (11)") and row 11 ("aggregate
//!   amount beneficially owned") values are read from the rest of the label's
//!   line and the next few lines, up to the next row label.
//! * Event date: the date nearest the "(Date of Event ...)" caption, first
//!   before it, then after.
//! * Item 4: from the last line that starts with an `Item 4` heading to the
//!   next `Item 5` heading; its group is the registered
//!   `activist.new_13d_by_intent@1` rule (first match wins).

use crate::pattern::Pattern;
use oe_core::Date;

/// The registered `activist.new_13d_by_intent@1` rules, in order
/// (`studies/specs/activist.new_13d_by_intent.v1.md`).
pub const INTENT_RULES: [(&str, &str); 3] = [
    (
        "engagement",
        r"(nominat\w*.{0,80}(director|board|candidate)|cooperation agreement|settlement agreement|special (general )?meeting|proxy (contest|fight|solicitation)|solicit\w* (of )?proxies|(delivered|sent|submitted) (a|an open) letter|letter to the (board|issuer|company)|dissatisfied|disappointed|board representation|replace\w* .{0,40}(directors|board|management|chief executive)|encourag\w* the (issuer|company|board))",
    ),
    (
        "deal_or_placement",
        r"(business combination|merger agreement|plan of merger|in connection with the (closing|consummation|merger|acquisition|spin-?off|reorganization|initial public offering|ipo|offering|private placement)|tender offer|founder shares|sponsor|private placement|subscription agreement|securities purchase agreement|share purchase agreement|stock purchase agreement|exchange agreement|as consideration)",
    ),
    (
        "insider_or_controller",
        r"(in (his|her) capacity as|serves? as (a |the )?(member of the board|director|officer|chief|chairman|president|ceo)|(director|officer|chairman|chief executive officer|founder) of the (issuer|company)|employment agreement|equity awards?|compensat|exercise control|controlling (shareholder|stockholder)|majority (shareholder|stockholder)|pre-ipo)",
    ),
];

/// The intent group of an Item 4 text (`no_text` when missing or under 10
/// characters, `investment_only` when no rule matches).
pub fn intent_group(text: Option<&str>) -> &'static str {
    let Some(t) = text.filter(|t| t.trim().chars().count() >= 10) else {
        return "no_text";
    };
    for (name, src) in INTENT_RULES {
        if Pattern::new(src).is_match(t) {
            return name;
        }
    }
    "investment_only"
}

/// The fields E1 reads from one filing.
#[derive(Debug, Clone, PartialEq)]
pub struct TextFields {
    pub event_date: Option<Date>,
    pub largest_percent: Option<f64>,
    pub largest_shares: Option<f64>,
    /// Reporting-person cover pages ("name of reporting person" labels).
    pub persons: usize,
    /// Item 4 as line numbers of the body (`start` = heading, `end` exclusive).
    pub item4_span: Option<(usize, usize)>,
    pub item4_group: &'static str,
}

/// The rule set: E1 (`research.sc13d_text@1`, frozen) or R2
/// (`research.sc13d_history@2`: stricter item headings, the Item 4 heading
/// that has an Item 5 after it, one-edit month names, split row-11 labels).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rules {
    E1,
    R2,
}

/// Reads the E1 fields from a filing's plain-text body.
pub fn extract(body: &str) -> TextFields {
    extract_with(body, Rules::E1)
}

/// Reads the fields with the given rule set.
pub fn extract_with(body: &str, rules: Rules) -> TextFields {
    let lines: Vec<&str> = body.split('\n').collect();
    let cover_end = first_heading(&lines, '1', rules).unwrap_or(lines.len());
    let cover = &lines[..cover_end];

    let pct_label = Pattern::new(r"percent(age)?\s*of\s*(the\s*)?(outstanding\s*)?(class|series)");
    let amt_label = Pattern::new(r"aggregate\s*amount\s*(beneficially\s*)?owned");
    let name_label = Pattern::new(r"names?\s*of\s*(the\s*)?reporting\s*persons?");

    let mut percents = Vec::new();
    let mut shares = Vec::new();
    let mut persons = 0;
    for (i, line) in cover.iter().enumerate() {
        if name_label.is_match(line) {
            persons += 1;
        }
        if let Some((_, end)) = pct_label.find(line) {
            percents.extend(window_values(cover, i, &line[end..], Value::Percent, rules));
        } else if let Some((_, end)) = amt_label.find(line) {
            shares.extend(window_values(cover, i, &line[end..], Value::Shares, rules));
        }
    }
    let max = |v: Vec<f64>| {
        v.into_iter()
            .fold(None, |m: Option<f64>, x| Some(m.map_or(x, |m| m.max(x))))
    };

    let item4_span = item4_span(&lines, rules);
    let item4_text = item4_span.map(|(s, e)| {
        lines[s..e]
            .iter()
            .map(|l| l.trim())
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    });
    TextFields {
        event_date: event_date(&lines, rules),
        largest_percent: max(percents),
        largest_shares: max(shares),
        persons,
        item4_span,
        item4_group: intent_group(item4_text.as_deref()),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Value {
    Percent,
    Shares,
}

/// Lines that end a label's value: the next cover row.
fn is_next_row(line: &str, kind: Value) -> bool {
    let l = line.to_ascii_lowercase();
    let row = row_number(&l);
    match kind {
        Value::Percent => {
            row.is_some_and(|n| n >= 14)
                || l.contains("type of reporting")
                || l.contains("aggregate amount")
                || l.contains("name of reporting")
                || l.contains("names of reporting")
        }
        Value::Shares => {
            row.is_some_and(|n| n >= 12)
                || l.contains("check if")
                || l.contains("check box")
                || l.contains("excludes certain")
                || l.contains("percent of class")
                || l.contains("type of reporting")
        }
    }
}

/// A leading row number such as `14`, `14.`, `(14)` or `13a.` with nothing
/// else on the line but a label (`14 | TYPE ...`).
fn row_number(l: &str) -> Option<u32> {
    let t = l.trim().trim_start_matches(['|', '(', ' ']);
    let digits: String = t.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() || digits.len() > 2 {
        return None;
    }
    let after = &t[digits.len()..];
    let after = after.trim_start_matches(['a', 'b', 'c']);
    let next = after.chars().next();
    // `12` alone, `12.`, `(12)`, `12 |` or `12 LABEL`; not `12,345` or `12.5%`.
    match next {
        None => Some(digits.parse().ok()?),
        Some(c) if c == ')' || c == '|' || c == ' ' || c == ':' => Some(digits.parse().ok()?),
        Some('.') if !after[1..].starts_with(|c: char| c.is_ascii_digit()) => {
            Some(digits.parse().ok()?)
        }
        _ => None,
    }
}

/// True for a line that is only a row number (`12`, `(13)`, `13a.`, `|`).
fn is_bare_row(line: &str) -> bool {
    let t: String = line
        .chars()
        .filter(|c| !matches!(c, '|' | ' ' | '(' | ')' | '.' | ':'))
        .collect();
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    t.is_empty() || ((1..=2).contains(&digits) && matches!(&t[digits..], "" | "a" | "b" | "c"))
}

/// Values stated for one label: the rest of its line, then up to four
/// following non-empty lines until the next row.
fn window_values(lines: &[&str], at: usize, rest: &str, kind: Value, rules: Rules) -> Vec<f64> {
    let mut texts = vec![after_label(rest, kind)];
    let mut taken = 0;
    for line in lines.iter().skip(at + 1) {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if is_next_row(t, kind) {
            break;
        }
        taken += 1;
        if taken > 4 {
            break;
        }
        if is_bare_row(t) {
            continue;
        }
        // R2: "... | REPORTING PERSON | 15,474,934": read after the label.
        let t = match (rules, kind) {
            (Rules::R2, Value::Shares) => after_reporting_person(t),
            _ => t,
        };
        texts.push(t.to_string());
    }
    match kind {
        Value::Percent => {
            let all: Vec<f64> = texts.iter().flat_map(|t| percents_in(t)).collect();
            if !all.is_empty() {
                return all;
            }
            texts
                .iter()
                .filter_map(|t| leading_number(t))
                .filter(|v| *v <= 100.0)
                .take(1)
                .collect()
        }
        Value::Shares => texts
            .iter()
            .filter_map(|t| leading_number(t))
            .take(1)
            .collect(),
    }
}

/// The text after a label phrase, past "represented by amount in row (11)" or
/// "by each reporting person".
fn after_label(rest: &str, kind: Value) -> String {
    let l = rest.to_ascii_lowercase();
    let cut = match kind {
        Value::Percent => ["(11)", "row 11", "row11", "( 11 )"]
            .iter()
            .filter_map(|m| l.find(m).map(|i| i + m.len()))
            .max(),
        Value::Shares => ["or entity", "person", "persons"]
            .iter()
            .filter_map(|m| l.find(m).map(|i| i + m.len()))
            .max(),
    };
    let s = match cut {
        Some(c) => &rest[c..],
        None => rest,
    };
    s.trim_start_matches([':', ' ', '|', ')', 's', 'S'])
        .to_string()
}

/// Numbers followed (after spaces) by `%`, at most 100.
fn percents_in(t: &str) -> Vec<f64> {
    let b = t.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_digit()
            && (i == 0 || !(b[i - 1].is_ascii_digit() || b[i - 1] == b'.' || b[i - 1] == b','))
        {
            let mut j = i;
            while j < b.len() && (b[j].is_ascii_digit() || b[j] == b'.') {
                j += 1;
            }
            let num = t[i..j].trim_end_matches('.');
            let mut k = j;
            while k < b.len() && b[k] == b' ' {
                k += 1;
            }
            if k < b.len() && b[k] == b'%' {
                if let Ok(v) = num.parse::<f64>() {
                    if v <= 100.0 {
                        out.push(v);
                    }
                }
            }
            i = j.max(i + 1);
        } else {
            i += 1;
        }
    }
    out
}

/// The number a value cell starts with, after words such as "approximately".
/// Thousands groups stop a glued footnote marker (`17,470,8624` -> 17,470,862).
fn leading_number(t: &str) -> Option<f64> {
    let mut s = t.trim();
    loop {
        let lower = s.to_ascii_lowercase();
        let before = s.len();
        for w in ["approximately", "approx.", "about", "*", "|", "$"] {
            if lower.starts_with(w) {
                s = s[w.len()..].trim_start();
                break;
            }
        }
        if s.len() == before {
            break;
        }
    }
    let b = s.as_bytes();
    let lead = b.iter().take_while(|c| c.is_ascii_digit()).count();
    if lead == 0 {
        return None;
    }
    let mut digits = s[..lead].to_string();
    let mut i = lead;
    if lead <= 3 {
        while i + 4 <= b.len() && b[i] == b',' && b[i + 1..i + 4].iter().all(u8::is_ascii_digit) {
            digits.push_str(&s[i + 1..i + 4]);
            i += 4;
        }
    }
    if i + 1 < b.len() && b[i] == b'.' && b[i + 1].is_ascii_digit() {
        let frac = b[i + 1..].iter().take_while(|c| c.is_ascii_digit()).count();
        digits.push('.');
        digits.push_str(&s[i + 1..i + 1 + frac]);
    }
    digits.parse().ok()
}

/// The text after the last "person(s)" of a line that holds "reporting
/// person" (R2), else the whole line.
fn after_reporting_person(t: &str) -> &str {
    let lower = t.to_ascii_lowercase();
    if !lower.contains("reporting person") {
        return t;
    }
    match lower.rfind("person") {
        Some(i) => {
            let rest = &t[i + "person".len()..];
            rest.strip_prefix(['s', 'S']).unwrap_or(rest)
        }
        None => t,
    }
}

/// The line of the first heading `Item <n>` (`n` a single digit).
fn first_heading(lines: &[&str], n: char, rules: Rules) -> Option<usize> {
    lines.iter().position(|l| heading(l, rules) == Some(n))
}

fn heading(line: &str, rules: Rules) -> Option<char> {
    match rules {
        Rules::E1 => heading_number(line),
        Rules::R2 => heading_number_r2(line),
    }
}

/// R2: `Item 4.`, `Items 4.`, `| ITEM 4: Purpose`, `Item No. 4`, but not
/// `Item 4 above summarizes...` (a sentence: the next word is lower-case).
fn heading_number_r2(line: &str) -> Option<char> {
    let t = line.trim_start().trim_start_matches('|').trim_start();
    let word = t.get(..5).map(str::to_ascii_lowercase)?;
    let rest = if word == "items" {
        &t[5..]
    } else if word.starts_with("item") {
        &t[4..]
    } else {
        return None;
    };
    let rest = rest.trim_start();
    let rest = match rest.get(..3) {
        Some(p) if p.eq_ignore_ascii_case("no.") => rest[3..].trim_start(),
        _ => rest,
    };
    let mut chars = rest.chars();
    let d = chars.next().filter(char::is_ascii_digit)?;
    let after = chars.as_str();
    if after.starts_with(|c: char| c.is_alphanumeric() || c == '_') {
        return None;
    }
    let tail = after.trim_start_matches(|c: char| {
        matches!(c, '.' | ':' | ')' | '|' | '-' | '\u{2013}' | '\u{2014}') || c.is_whitespace()
    });
    match tail.chars().next() {
        None => Some(d),
        Some(c) if c.is_uppercase() || c.is_ascii_digit() || c == '(' => Some(d),
        _ => None,
    }
}

/// `Item 4.`, `| ITEM 4:`, `Item No. 4` at the start of a line -> '4'.
fn heading_number(line: &str) -> Option<char> {
    let t = line.trim_start().trim_start_matches('|').trim_start();
    let lower = t.to_ascii_lowercase();
    let rest = lower.strip_prefix("item")?.trim_start();
    let rest = rest
        .strip_prefix("no.")
        .map(str::trim_start)
        .unwrap_or(rest);
    let mut chars = rest.chars();
    let d = chars.next().filter(char::is_ascii_digit)?;
    match chars.next() {
        Some(c) if c.is_alphanumeric() || c == '_' => None,
        _ => Some(d),
    }
}

/// From the last `Item 4` heading to the next `Item 5` heading (else the
/// next `Item 6` or later heading).
fn item4_span(lines: &[&str], rules: Rules) -> Option<(usize, usize)> {
    if rules == Rules::R2 {
        return item4_span_r2(lines);
    }
    let start = lines.iter().rposition(|l| heading_number(l) == Some('4'))?;
    let after = |digits: &str| {
        lines
            .iter()
            .enumerate()
            .skip(start + 1)
            .find(|(_, l)| heading_number(l).is_some_and(|d| digits.contains(d)))
            .map(|(i, _)| i)
    };
    let end = after("5").or_else(|| after("6789"))?;
    Some((start, end))
}

/// R2: the last Item 4 heading that has an Item 5 heading after it, to the
/// first Item 5 heading after it; else the last Item 4 heading to the next
/// Item 6..9 heading.
fn item4_span_r2(lines: &[&str]) -> Option<(usize, usize)> {
    let heads: Vec<(usize, char)> = lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| heading_number_r2(l).map(|d| (i, d)))
        .collect();
    let next_after = |start: usize, digits: &str| {
        heads
            .iter()
            .find(|(i, d)| *i > start && digits.contains(*d))
            .map(|(i, _)| *i)
    };
    let fours: Vec<usize> = heads
        .iter()
        .filter(|(_, d)| *d == '4')
        .map(|(i, _)| *i)
        .collect();
    if let Some(&start) = fours.iter().rev().find(|&&s| next_after(s, "5").is_some()) {
        return Some((start, next_after(start, "5")?));
    }
    let start = *fours.last()?;
    Some((start, next_after(start, "6789")?))
}

/// The date written next to the "(Date of Event ...)" caption.
fn event_date(lines: &[&str], rules: Rules) -> Option<Date> {
    let find_date = |s: &str| find_date_with(s, rules);
    let caption = Pattern::new(r"date\s*of\s*(the\s*)?event");
    let at = lines.iter().position(|l| caption.is_match(l))?;
    let line = lines[at];
    let (cs, ce) = caption.find(line)?;
    if let Some(d) = find_date(&line[..cs]) {
        return Some(d);
    }
    let before = lines[..at]
        .iter()
        .rev()
        .filter(|l| !l.trim().is_empty())
        .take(4);
    for l in before {
        if let Some(d) = find_date(l) {
            return Some(d);
        }
    }
    if let Some(d) = find_date(&line[ce..]) {
        return Some(d);
    }
    lines[at + 1..]
        .iter()
        .filter(|l| !l.trim().is_empty())
        .take(2)
        .find_map(|l| find_date(l))
}

const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

fn month_of(token: &str) -> Option<u32> {
    let t = token.trim_end_matches('.');
    if t.len() < 3 {
        return None;
    }
    MONTHS
        .iter()
        .position(|m| {
            *m == t || (t.len() >= 3 && m.starts_with(t) && (t.len() == 3 || t == "sept"))
        })
        .map(|i| i as u32 + 1)
}

fn number_of(token: &str) -> Option<u32> {
    let t = token.trim_end_matches(|c: char| !c.is_ascii_digit());
    let t = t
        .trim_end_matches("st")
        .trim_end_matches("nd")
        .trim_end_matches("rd")
        .trim_end_matches("th");
    if t.is_empty() || !t.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    t.parse().ok()
}

/// R2: a token of five or more letters one edit away from a full month name.
fn month_near(token: &str) -> Option<u32> {
    let t = token.trim_end_matches('.');
    if t.len() < 5 || !t.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    MONTHS
        .iter()
        .position(|m| edit_distance_at_most_one(t, m))
        .map(|i| i as u32 + 1)
}

fn edit_distance_at_most_one(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    if long.len() - short.len() > 1 {
        return false;
    }
    let prefix = short.iter().zip(long).take_while(|(x, y)| x == y).count();
    if short.len() == long.len() {
        short[prefix..].len() <= 1 || short[prefix + 1..] == long[prefix + 1..]
    } else {
        short[prefix..] == long[prefix + 1..]
    }
}

/// The first date written in `s`: `June 2, 2015`, `2 June 2015`, `6/2/2015`,
/// `2015-06-02`.
pub fn find_date(s: &str) -> Option<Date> {
    find_date_with(s, Rules::E1)
}

/// [`find_date`] with the given rule set (R2 also reads one-edit month names).
pub fn find_date_with(s: &str, rules: Rules) -> Option<Date> {
    let month_of = |t: &str| {
        month_of(t).or_else(|| match rules {
            Rules::R2 => month_near(t),
            Rules::E1 => None,
        })
    };
    let lower = s.to_ascii_lowercase();
    let tokens: Vec<String> = lower
        .split(|c: char| c.is_whitespace() || c == ',' || c == '|' || c == '(' || c == ')')
        .filter(|t| !t.is_empty())
        .map(|t| t.trim_end_matches(['*', ';', ':']).to_string())
        .collect();
    let year = |t: &str| {
        let d: String = t.chars().take_while(char::is_ascii_digit).collect();
        (d.len() == 4)
            .then(|| d.parse::<i32>().ok())
            .flatten()
            .filter(|y| (1980..=2100).contains(y))
    };
    for (i, t) in tokens.iter().enumerate() {
        let next = |k: usize| tokens.get(i + k).map(String::as_str).unwrap_or("");
        if let Some(m) = month_of(t) {
            if let (Some(d), Some(y)) = (number_of(next(1)), year(next(2))) {
                if let Some(date) = Date::from_ymd(y, m, d) {
                    return Some(date);
                }
            }
        }
        if let (Some(d), Some(m), Some(y)) = (number_of(t), month_of(next(1)), year(next(2))) {
            if t.chars().all(|c| c.is_ascii_digit()) {
                if let Some(date) = Date::from_ymd(y, m, d) {
                    return Some(date);
                }
            }
        }
        let parts: Vec<&str> = t.split('/').collect();
        if parts.len() == 3 {
            let y = parts[2].trim_end_matches(|c: char| !c.is_ascii_digit());
            let y: Option<i32> = match y.len() {
                4 => y.parse().ok(),
                2 => y.parse::<i32>().ok().map(|y| 2000 + y),
                _ => None,
            };
            if let (Ok(m), Ok(d), Some(y)) = (parts[0].parse(), parts[1].parse(), y) {
                if let Some(date) = Date::from_ymd(y, m, d) {
                    return Some(date);
                }
            }
        }
        let parts: Vec<&str> = t.split('-').collect();
        if parts.len() == 3 && parts[0].len() == 4 {
            if let (Ok(y), Ok(m), Ok(d)) = (parts[0].parse(), parts[1].parse(), parts[2].parse()) {
                if let Some(date) = Date::from_ymd(y, m, d) {
                    return Some(date);
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILING: &str = "SCHEDULE 13D
(Name, Address and Telephone Number of Person Authorized to Receive Notices and Communications)
June 2, 2015
(Date of Event which Requires Filing of this Statement)
1 | NAMES OF REPORTING PERSONS
Example Fund LP
11 | AGGREGATE AMOUNT BENEFICIALLY OWNED BY EACH REPORTING PERSON
17,470,8624
12
13 | PERCENT OF CLASS REPRESENTED BY AMOUNT IN ROW (11)
31.3%5
14 | TYPE OF REPORTING PERSON
PN
1 | NAMES OF REPORTING PERSONS
Example GP LLC
Aggregate amount beneficially owned by each reporting person: 1,000
Percent of class represented by amount in Row (11): Less than 1%
14. Type of reporting person
Item 1. Security and Issuer
Item 4. Purpose of Transaction
The Reporting Persons may nominate candidates to the Board of Directors of the Issuer.
Item 5. Interest in Securities of the Issuer
";

    #[test]
    fn cover_pages_date_and_item4_are_read() {
        let f = extract(FILING);
        assert_eq!(f.event_date, Date::from_ymd(2015, 6, 2));
        assert_eq!(f.largest_percent, Some(31.3));
        assert_eq!(f.largest_shares, Some(17_470_862.0));
        assert_eq!(f.persons, 2);
        assert_eq!(f.item4_span, Some((19, 21)));
        assert_eq!(f.item4_group, "engagement");
    }

    #[test]
    fn values_and_dates_in_their_written_forms() {
        assert_eq!(percents_in("19.9%2 and 7.20 %"), vec![19.9, 7.2]);
        assert_eq!(leading_number("10.9(2)"), Some(10.9));
        assert_eq!(leading_number("4957718.24 shares"), Some(4_957_718.24));
        assert_eq!(leading_number("Approximately 5.2% (1)"), Some(5.2));
        assert_eq!(find_date("11/2/2020"), Date::from_ymd(2020, 11, 2));
        assert_eq!(find_date("Sept. 15, 2009"), Date::from_ymd(2009, 9, 15));
        assert_eq!(find_date("15 September 2009"), Date::from_ymd(2009, 9, 15));
        assert_eq!(find_date("(415) 616-1100"), None);
        assert_eq!(intent_group(Some("short")), "no_text");
        assert_eq!(
            intent_group(Some("For investment purposes only.")),
            "investment_only"
        );
        assert_eq!(row_number("14 | type"), Some(14));
        assert_eq!(row_number("12.5%"), None);
        assert!(is_bare_row("(12)"));
        assert!(!is_bare_row("100%"));
    }

    #[test]
    fn r2_reads_headings_spans_months_and_split_labels() {
        assert_eq!(
            heading_number_r2("Item 4. Purpose of Transaction"),
            Some('4')
        );
        assert_eq!(heading_number_r2("Items 4. Purpose"), Some('4'));
        assert_eq!(heading_number_r2("| ITEM 4: | (a)"), Some('4'));
        assert_eq!(heading_number_r2("Item 4"), Some('4'));
        assert_eq!(
            heading_number_r2("Item 4 above summarizes the agreement."),
            None
        );
        assert_eq!(heading_number_r2("Item 4 below describes"), None);
        assert_eq!(heading_number_r2("Item 45. Other"), None);
        let lines = [
            "Item 3. Funds",
            "Item 4 below describes the plan.",
            "Item 4. Purpose of Transaction",
            "The Reporting Persons may nominate directors.",
            "Item 5. Interest",
            "Item 6. Contracts",
            "Item 4 above summarizes the agreement.",
            "Item 7. Exhibits",
        ];
        assert_eq!(item4_span_r2(&lines), Some((2, 4)));
        assert_eq!(item4_span(&lines, Rules::E1), Some((6, 7)));
        assert_eq!(
            find_date_with("Setember 28, 2018", Rules::R2),
            Date::from_ymd(2018, 9, 28)
        );
        assert_eq!(find_date_with("Setember 28, 2018", Rules::E1), None);
        assert_eq!(
            find_date_with("match 5, 2020", Rules::R2),
            Date::from_ymd(2020, 3, 5)
        );
        assert!(!edit_distance_at_most_one("august", "auger"));
        assert_eq!(
            after_reporting_person("REPORTING PERSON | 15,474,934"),
            " | 15,474,934"
        );
        let body = "11 | AGGREGATE AMOUNT BENEFICIALLY OWNED BY EACH
REPORTING PERSON | 15,474,934
12 | CHECK BOX
";
        assert_eq!(
            extract_with(body, Rules::R2).largest_shares,
            Some(15_474_934.0)
        );
        assert_eq!(extract_with(body, Rules::E1).largest_shares, None);
    }
}
