//! Reads the Item 5.02 section of a Form 8-K (departure or appointment of
//! directors and officers) with the fixed word lists of
//! `events/specs/company.leadership_change.v2.md`. Free text, so the result
//! is "what the sentences say", never why. Std only.

/// The most characters of the section that are kept and read.
pub const MAX_SECTION_CHARS: usize = 20_000;

/// What one sentence reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ChangeKind {
    Departure,
    Appointment,
}

impl ChangeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ChangeKind::Departure => "departure",
            ChangeKind::Appointment => "appointment",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub kind: ChangeKind,
    /// The name as written; empty when none was found.
    pub person: String,
    /// A role word, long form; empty when none was found.
    pub role: String,
    /// The sentence, whitespace folded (kept for the maintainer's checks).
    pub sentence: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    pub changes: Vec<Change>,
    /// `departure`, `appointment`, `pay` or `other`: the set found, sorted.
    pub kinds: Vec<&'static str>,
}

/// A filing's HTML as lines of text: scripts and styles removed, block tags
/// become line breaks, entities decoded, spaces folded.
pub fn html_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len() / 3);
    let lower = html.to_ascii_lowercase();
    let bytes = html.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let Some(end) = html[i..].find('>') else {
                break;
            };
            let tag = &lower[i + 1..i + end];
            let name: String = tag
                .trim_start_matches('/')
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric())
                .collect();
            if (name == "script" || name == "style") && !tag.starts_with('/') {
                let close = format!("</{name}");
                i = match lower[i..].find(&close) {
                    Some(p) => i + p,
                    None => html.len(),
                };
                continue;
            }
            if matches!(
                name.as_str(),
                "br" | "p" | "div" | "tr" | "li" | "table" | "h1" | "h2" | "h3" | "h4" | "hr"
            ) {
                out.push('\n');
            } else if matches!(name.as_str(), "td" | "th") {
                out.push(' ');
            }
            i += end + 1;
        } else {
            let next = html[i..].find('<').map_or(html.len(), |p| i + p);
            out.push_str(&html[i..next]);
            i = next;
        }
    }
    let decoded = oe_core::text::decode_entities_lenient(&out).replace('\u{a0}', " ");
    let mut text = String::with_capacity(decoded.len());
    for line in decoded.lines() {
        let folded = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if !folded.is_empty() {
            text.push_str(&folded);
            text.push('\n');
        }
    }
    text
}

fn heading_number(line: &str) -> Option<String> {
    let l = line.trim_start();
    if l.len() < 6 || !l.is_char_boundary(5) || !l[..5].eq_ignore_ascii_case("item ") {
        return None;
    }
    let rest = &l[5..];
    let num: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let num = num.trim_end_matches('.');
    let (a, b) = num.split_once('.')?;
    (a.chars().all(|c| c.is_ascii_digit())
        && !a.is_empty()
        && b.chars().all(|c| c.is_ascii_digit())
        && !b.is_empty())
    .then(|| num.to_string())
}

/// The text of the Item 5.02 section: after the line that starts with
/// "Item 5.02" up to the next "Item <n>.<n>" heading or "Signature(s)", cut at
/// [`MAX_SECTION_CHARS`]. `text` comes from [`html_text`]. `None` without the
/// heading, or with an empty section.
pub fn item_502_section(text: &str) -> Option<String> {
    let mut lines = text.lines();
    let mut section = String::new();
    let mut inside = false;
    for line in lines.by_ref() {
        match heading_number(line) {
            Some(n) if n == "5.02" && !inside => {
                inside = true;
                // The heading line itself may continue with the text.
                let after = line.trim_start()[5..]
                    .trim_start_matches(|c: char| c.is_ascii_digit() || c == '.')
                    .trim_start_matches([' ', '.', ':', '-', '\u{2013}', '\u{2014}']);
                // Keep the heading's title words out: only text after the
                // standard title counts.
                let after = strip_title(after);
                if !after.is_empty() {
                    section.push_str(after);
                    section.push('\n');
                }
            }
            Some(_) if inside => break,
            None if inside => {
                let l = line.trim().to_ascii_lowercase();
                if l == "signature" || l == "signatures" {
                    break;
                }
                section.push_str(line);
                section.push('\n');
            }
            _ => {}
        }
        if section.chars().count() > MAX_SECTION_CHARS {
            break;
        }
    }
    let kept: String = drop_title_lines(&section)
        .chars()
        .take(MAX_SECTION_CHARS)
        .collect();
    let kept = kept.trim().to_string();
    (!kept.is_empty()).then_some(kept)
}

/// The item's printed title, wrapped over lines or repeated as a lettered
/// caption ("(e) Compensatory Arrangements of Certain Officers"), is part of
/// the heading, not of the section: leading lines made only of its words go.
fn drop_title_lines(section: &str) -> String {
    const TITLE: &str = "departure of directors or certain officers; election of directors; appointment of certain officers; compensatory arrangements of certain officers";
    let norm = |l: &str| -> String {
        let mut t = l
            .trim()
            .to_ascii_lowercase()
            .replace("compensation arrangements", "compensatory arrangements");
        // a leading "(a)" caption letter
        if t.starts_with('(') {
            if let Some(close) = t.find(')') {
                if close <= 3 {
                    t = t[close + 1..].trim_start().to_string();
                }
            }
        }
        t.trim_matches(|c: char| c == '.' || c == ':' || c == ' ')
            .to_string()
    };
    let mut lines = section.lines().peekable();
    while let Some(l) = lines.peek() {
        let n = norm(l);
        if n.is_empty() || TITLE.contains(n.as_str()) {
            lines.next();
        } else {
            break;
        }
    }
    let mut out = String::new();
    for l in lines {
        out.push_str(l);
        out.push('\n');
    }
    out
}

/// "Departure of Directors or Certain Officers; Election of Directors; ..."
/// is the item's printed title: dropped when the heading line carries it.
fn strip_title(s: &str) -> &str {
    let lower = s.to_ascii_lowercase();
    let title = "departure of directors or certain officers; election of directors; appointment of certain officers; compensatory arrangements of certain officers";
    if lower.starts_with(title) {
        return s[title.len()..].trim_start_matches([' ', '.', ':']);
    }
    // Shorter titles seen in the wild end at the first full stop of the line.
    if lower.starts_with("departure of directors") || lower.starts_with("election of directors") {
        return "";
    }
    s
}

const DEPARTURE: &[&str] = &[
    "resign",
    "retire",
    "step down",
    "stepping down",
    "will not stand for re-election",
    "not stand for re-election",
    "not be standing for re-election",
    "removed",
    "cease to serve",
    "ceased to serve",
    "departure",
    "passed away",
    "death of",
];
const APPOINT_VERBS: &[&str] = &[
    "appointed",
    "elected",
    "named",
    "promoted",
    "designated",
    "hired",
    "has joined",
];
const APPOINT_AFTER_ROLE: &[&str] = &["will serve", "has been appointed", "has been elected"];
const PAY: &[&str] = &[
    "compensation",
    "employment agreement",
    "bonus",
    "severance",
    "equity award",
    "incentive plan",
    "retention",
    "salary",
];

/// Role words (lowercase), long forms first; the second item is the long form
/// shown.
const ROLES: &[(&str, &str)] = &[
    ("chief executive officer", "chief executive officer"),
    ("chief financial officer", "chief financial officer"),
    ("chief operating officer", "chief operating officer"),
    ("chief accounting officer", "chief accounting officer"),
    (
        "principal accounting officer",
        "principal accounting officer",
    ),
    ("lead independent director", "lead independent director"),
    ("executive chair", "executive chair"),
    ("general counsel", "general counsel"),
    ("controller", "controller"),
    ("president", "president"),
    ("chairwoman", "chair"),
    ("chairman", "chair"),
    ("chair", "chair"),
    ("director", "director"),
    ("secretary", "secretary"),
    ("treasurer", "treasurer"),
    ("ceo", "chief executive officer"),
    ("cfo", "chief financial officer"),
    ("coo", "chief operating officer"),
];

/// Words that break a name: roles, committees and sentence starters.
const NOT_NAME: &[&str] = &[
    "chief",
    "executive",
    "officer",
    "president",
    "chairman",
    "chairwoman",
    "chair",
    "director",
    "directors",
    "secretary",
    "treasurer",
    "controller",
    "ceo",
    "cfo",
    "coo",
    "counsel",
    "general",
    "vice",
    "senior",
    "interim",
    "lead",
    "independent",
    "non-executive",
    "principal",
    "accounting",
    "financial",
    "operating",
    "legal",
    "board",
    "committee",
    "company",
    "inc",
    "corp",
    "corporation",
    "llc",
    "ltd",
    "item",
    "form",
    "securities",
    "exchange",
    "act",
    "commission",
    "the",
    "on",
    "in",
    "as",
    "at",
    "effective",
    "pursuant",
    "following",
    "upon",
    "additionally",
    "subsequently",
    "also",
    "further",
    "immediately",
    "prior",
    "accordingly",
    "concurrently",
    "separately",
    "however",
    "departure",
    "election",
    "appointment",
    "compensatory",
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
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
    "mr",
    "ms",
    "mrs",
    "dr",
    "our",
    "his",
    "her",
    "its",
    "this",
    "that",
    "there",
    "such",
    "each",
    "all",
    "any",
    "he",
    "she",
    "they",
    "we",
    "i",
    "a",
    "an",
    "and",
    "or",
    "of",
    "to",
    "for",
    "by",
    "with",
    "from",
    "has",
    "have",
    "had",
    "was",
    "were",
    "is",
    "be",
    "will",
    "not",
    "no",
    "if",
    "when",
    "while",
    "after",
    "before",
    "since",
    "until",
    "about",
    "audit",
    "compensation",
    "nominating",
    "governance",
    "annual",
    "meeting",
    "stockholders",
    "shareholders",
    "united",
    "states",
    "new",
    "york",
];

fn clean_word(w: &str) -> &str {
    w.trim_matches(|c: char| {
        matches!(
            c,
            ',' | ';' | ':' | '(' | ')' | '"' | '\u{201c}' | '\u{201d}' | '\u{2019}' | '\u{2018}'
        )
    })
}

fn name_like(w: &str) -> bool {
    let core = w.strip_suffix('.').unwrap_or(w);
    let mut chars = core.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_uppercase() {
        return false;
    }
    if core.chars().count() == 1 {
        return w.ends_with('.'); // an initial
    }
    // "Smith", "O'Brien", "Jean-Luc", "McDonald"; no digits, not all caps ("CEO").
    core.chars()
        .all(|c| c.is_alphabetic() || c == '\'' || c == '-' || c == '\u{2019}')
        && !core.chars().all(|c| c.is_uppercase() || c == '-')
}

/// The first run of two to four name-like words that no stop word breaks.
fn find_person(sentence: &str) -> String {
    let mut run: Vec<String> = Vec::new();
    let flush = |run: &mut Vec<String>| -> Option<String> {
        let r = std::mem::take(run);
        (2..=4).contains(&r.len()).then(|| r.join(" "))
    };
    for raw in sentence.split_whitespace() {
        let ends_phrase = raw.ends_with(',') || raw.ends_with(';') || raw.ends_with(':');
        let w = clean_word(raw);
        let bare = w.trim_end_matches('.').to_ascii_lowercase();
        let initial = w.chars().count() == 2 && w.ends_with('.') && name_like(w);
        let usable =
            !w.is_empty() && name_like(w) && (initial || !NOT_NAME.contains(&bare.as_str()));
        if usable {
            run.push(w.trim_end_matches(',').to_string());
            if ends_phrase {
                if let Some(p) = flush(&mut run) {
                    return p;
                }
            }
        } else if let Some(p) = flush(&mut run) {
            return p;
        }
    }
    flush(&mut run).unwrap_or_default()
}

/// Whole-word position of `needle` (lowercase) in `hay` (lowercase).
fn find_word(hay: &str, needle: &str, from: usize) -> Option<usize> {
    let mut at = from;
    while let Some(p) = hay[at..].find(needle) {
        let s = at + p;
        let e = s + needle.len();
        let before = hay[..s].chars().next_back();
        let after = hay[e..].chars().next();
        let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric());
        if !word(before) && !word(after) {
            return Some(s);
        }
        at = e;
        if at >= hay.len() {
            break;
        }
    }
    None
}

/// The first role word of a lowercase sentence (earliest position, longest
/// match there), as `(position, long form)`.
fn find_role(lower: &str) -> Option<(usize, &'static str)> {
    let mut best: Option<(usize, usize, &'static str)> = None;
    for (word, long) in ROLES {
        if let Some(p) = find_word(lower, word, 0) {
            if best.is_none_or(|(bp, bl, _)| p < bp || (p == bp && word.len() > bl)) {
                best = Some((p, word.len(), long));
            }
        }
    }
    // "chief <word> officer"
    let mut at = 0;
    while let Some(p) = find_word(lower, "chief", at) {
        let rest = &lower[p + 5..];
        let mut words = rest.split_whitespace();
        if let (Some(_), Some(o)) = (words.next(), words.next()) {
            if o.trim_matches(|c: char| !c.is_alphabetic()) == "officer"
                && best.is_none_or(|(bp, _, _)| p < bp)
            {
                best = Some((p, 5, "chief officer"));
            }
        }
        at = p + 5;
    }
    best.map(|(p, _, l)| (p, l))
}

/// Sentences: cut at a full stop followed by a space and a capital letter,
/// except after titles, "Inc." and single-letter initials, and at line breaks.
pub fn sentences(section: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in section.lines() {
        let chars: Vec<char> = line.chars().collect();
        let mut start = 0;
        let mut i = 0;
        while i < chars.len() {
            if chars[i] == '.'
                && i + 2 < chars.len()
                && chars[i + 1] == ' '
                && chars[i + 2].is_uppercase()
            {
                let word_start = chars[..i]
                    .iter()
                    .rposition(|c| c.is_whitespace())
                    .map_or(0, |p| p + 1);
                let word: String = chars[word_start..i]
                    .iter()
                    .collect::<String>()
                    .to_ascii_lowercase();
                let abbreviation = word.chars().count() == 1
                    || matches!(
                        word.as_str(),
                        "mr" | "ms"
                            | "mrs"
                            | "dr"
                            | "inc"
                            | "corp"
                            | "co"
                            | "jr"
                            | "sr"
                            | "ltd"
                            | "u.s"
                            | "no"
                    );
                if !abbreviation {
                    let s: String = chars[start..=i].iter().collect();
                    out.push(s.trim().to_string());
                    start = i + 1;
                }
            }
            i += 1;
        }
        let s: String = chars[start..].iter().collect();
        if !s.trim().is_empty() {
            out.push(s.trim().to_string());
        }
    }
    out
}

/// Reads a section (from [`item_502_section`]).
pub fn read_section(section: &str) -> Reading {
    let mut changes = Vec::new();
    for sentence in sentences(section) {
        let lower = sentence.to_ascii_lowercase();
        let role = find_role(&lower);
        let person = find_person(&sentence);
        let departure = DEPARTURE.iter().any(|w| lower.contains(w))
            || (lower.contains("terminat")
                && (lower.contains("employment") || lower.contains("service")));
        let appointment = role.is_some()
            && (APPOINT_VERBS.iter().any(|v| {
                let mut at = 0;
                while let Some(p) = find_word(&lower, v, at) {
                    let after = &lower[p + v.len()..];
                    let window: String = after.chars().take(120).collect();
                    if find_role(&window).is_some() {
                        return true;
                    }
                    at = p + v.len();
                }
                false
            }) || APPOINT_AFTER_ROLE.iter().any(|w| {
                let (rp, _) = role.expect("checked");
                lower[rp..].find(w).is_some_and(|p| p <= 60)
            }));
        let make = |kind| Change {
            kind,
            person: person.clone(),
            role: role.map(|(_, r)| r.to_string()).unwrap_or_default(),
            sentence: sentence.clone(),
        };
        if departure {
            changes.push(make(ChangeKind::Departure));
        }
        if appointment {
            changes.push(make(ChangeKind::Appointment));
        }
    }
    let lower = section.to_ascii_lowercase();
    let mut kinds: Vec<&'static str> = Vec::new();
    for c in &changes {
        let k = c.kind.as_str();
        if !kinds.contains(&k) {
            kinds.push(k);
        }
    }
    if kinds.is_empty() {
        kinds.push(if PAY.iter().any(|w| lower.contains(w)) {
            "pay"
        } else {
            "other"
        });
    }
    kinds.sort_unstable();
    Reading { changes, kinds }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HTML: &str = r#"<html><head><style>p{color:red}</style></head><body>
<p><b>Item 5.02</b> Departure of Directors or Certain Officers; Election of Directors; Appointment of Certain Officers; Compensatory Arrangements of Certain Officers.</p>
<p>On March 5, 2026, John A. Smith notified Example Corp. (the &#8220;Company&#8221;) that he resigned as Chief Financial Officer, effective April 1, 2026.</p>
<p>On March 6, 2026, the Board appointed Mary O&#8217;Neil as Chief Financial Officer. Ms. O&#8217;Neil will receive an annual salary of $500,000.</p>
<p><b>Item 9.01</b> Financial Statements and Exhibits.</p>
<p>SIGNATURE</p></body></html>"#;

    #[test]
    fn finds_the_section_and_reads_who_left_and_who_joined() {
        let text = html_text(HTML);
        let section = item_502_section(&text).unwrap();
        assert!(section.starts_with("On March 5"), "{section}");
        assert!(!section.contains("Financial Statements"));
        let r = read_section(&section);
        assert_eq!(r.kinds, ["appointment", "departure"]);
        let dep = r
            .changes
            .iter()
            .find(|c| c.kind == ChangeKind::Departure)
            .unwrap();
        assert_eq!(dep.person, "John A. Smith");
        assert_eq!(dep.role, "chief financial officer");
        let app = r
            .changes
            .iter()
            .find(|c| c.kind == ChangeKind::Appointment)
            .unwrap();
        assert_eq!(app.person, "Mary O\u{2019}Neil");
        assert_eq!(app.role, "chief financial officer");
    }

    #[test]
    fn pay_only_and_other() {
        let r = read_section("The Company entered into a new employment agreement with its staff.");
        assert_eq!(r.kinds, ["pay"]);
        assert!(r.changes.is_empty());
        let r = read_section("Nothing of note is reported here.");
        assert_eq!(r.kinds, ["other"]);
    }

    #[test]
    fn a_cross_reference_is_not_a_heading() {
        let text = html_text("<p>See Item 5.02 above.</p><p>Item 8.01 Other</p>");
        assert!(item_502_section(&text).is_none());
    }

    #[test]
    fn abbreviations_do_not_split_sentences() {
        let s = sentences("Mr. Jones resigned from Example Inc. Then it ended. J. Smith joined.");
        // "Inc. Then" is not cut (a company suffix); "ended. J." is.
        assert_eq!(s.len(), 2, "{s:?}");
        let t = sentences("He resigned. Jane Doe was named president.");
        assert_eq!(t.len(), 2, "{t:?}");
    }

    #[test]
    fn names_skip_roles_and_sentence_starters() {
        assert_eq!(
            find_person("Effective immediately, Chief Executive Officer Jane Doe resigned"),
            "Jane Doe"
        );
        assert_eq!(find_person("The Board accepted the resignation"), "");
    }
}
