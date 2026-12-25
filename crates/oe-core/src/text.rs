//! Small text helpers that every SEC form parser needs: yes/no flags, numbers
//! as forms write them, entity references and markup tags. One copy, here, so
//! the parsers agree on what `"Y"` or `"1,250,000.00"` means.

/// `1` / `true` / `y` / `yes` → true, `0` / `false` / `n` / `no` → false
/// (ignoring case and surrounding spaces). Anything else is `None`.
pub fn parse_flag(text: &str) -> Option<bool> {
    match text.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "y" | "yes" => Some(true),
        "0" | "false" | "n" | "no" => Some(false),
        _ => None,
    }
}

/// A number as SEC forms write it: thousands separators, `$` and `%` signs and
/// surrounding spaces are ignored. `None` if what is left is empty or is not a
/// finite number (so `"NaN"` and `"inf"` are rejected, not read).
pub fn parse_decimal(text: &str) -> Option<f64> {
    let cleaned: String = text
        .chars()
        .filter(|c| !matches!(c, ',' | '$' | '%'))
        .collect();
    cleaned.trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

/// The character an entity stands for, given its name without `&` and `;`:
/// the five XML entities and numeric references (`#8217`, `#x41`).
pub fn entity_char(name: &str) -> Option<char> {
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        _ => name
            .strip_prefix("#x")
            .or_else(|| name.strip_prefix("#X"))
            .and_then(|h| u32::from_str_radix(h, 16).ok())
            .or_else(|| name.strip_prefix('#').and_then(|d| d.parse().ok()))
            .and_then(char::from_u32),
    }
}

/// Decodes entities leniently, as HTML readers must: the XML entities,
/// numeric references and `&nbsp;` (as a space). Anything unknown, or an `&`
/// with no `;` soon after it, is left as written.
pub fn decode_entities_lenient(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        let decoded = rest.find(';').filter(|&semi| semi <= 10).and_then(|semi| {
            let name = &rest[1..semi];
            let c = if name == "nbsp" {
                Some(' ')
            } else {
                entity_char(name)
            };
            c.map(|c| (c, semi))
        });
        match decoded {
            Some((c, semi)) => {
                out.push(c);
                rest = &rest[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The `key=value` lines of a `.meta.txt` sidecar, trimmed; lines without
/// `=` and empty values are skipped.
pub fn key_values(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.lines().filter_map(|line| {
        let (key, value) = line.split_once('=')?;
        let value = value.trim();
        (!value.is_empty()).then(|| (key.trim(), value))
    })
}

/// Byte index of the `>` that closes the tag starting at `s[0]` (`<`),
/// ignoring any `>` inside quoted attribute values. `None` if it never closes.
pub fn tag_end(s: &str) -> Option<usize> {
    let mut quote: Option<char> = None;
    for (i, c) in s.char_indices().skip(1) {
        match (quote, c) {
            (None, '"') | (None, '\'') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (None, '>') => return Some(i),
            _ => {}
        }
    }
    None
}

/// The base letter of a Latin letter with an accent (`é` -> `e`), so that
/// "Gutierrez" and "Gutiérrez" meet. Other characters are returned as given.
pub fn fold_accent(c: char) -> char {
    match c {
        'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'Á' | 'À' | 'Â' | 'Ä' | 'Ã' | 'Å' => 'a',
        'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Ì' | 'Î' | 'Ï' => 'i',
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' | 'Ó' | 'Ò' | 'Ô' | 'Ö' | 'Õ' | 'Ø' => 'o',
        'ú' | 'ù' | 'û' | 'ü' | 'Ú' | 'Ù' | 'Û' | 'Ü' => 'u',
        'ñ' | 'Ñ' => 'n',
        'ç' | 'Ç' => 'c',
        other => other,
    }
}

/// Lower-case key with surrounding spaces trimmed and internal whitespace runs
/// collapsed to a single space. Keeps distinct titles apart ("Class A Common
/// Stock" != "Class B Common Stock").
pub fn collapse_key(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for word in s.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        for c in word.chars() {
            out.extend(c.to_lowercase());
        }
    }
    out
}

/// Words that say nothing about who someone is: suffixes, honorifics,
/// degrees, and the legal forms of companies (ADR 0010, 2).
const NOT_NAME_TOKENS: &[&str] = &[
    "JR",
    "SR",
    "II",
    "III",
    "IV",
    "MR",
    "MRS",
    "MS",
    "DR",
    "MD",
    "PHD",
    "CPA",
    "ESQ",
    "INC",
    "LLC",
    "LP",
    "LLP",
    "LTD",
    "CORP",
    "CORPORATION",
    "CO",
    "PLC",
    "NV",
    "SA",
    "AG",
    "THE",
];

/// A person's or company's name as a set of lookup tokens: upper case,
/// accents folded, letters and digits only, split on spaces and other
/// punctuation (dots and apostrophes join: `L.P.` = `LP`, `O'Brien` =
/// `OBRIEN`), suffixes, honorifics and legal forms dropped, each token once,
/// in the order first seen. "SMITH JOHN A" (SEC order) and "John A. Smith"
/// give the same set. A name made only of dropped words keeps them, so
/// "The Co" still has tokens.
pub fn name_tokens(name: &str) -> Vec<String> {
    fn flush(word: &mut String, all: &mut Vec<String>) {
        if !word.is_empty() && !all.contains(word) {
            all.push(std::mem::take(word));
        }
        word.clear();
    }
    let mut all: Vec<String> = Vec::new();
    let mut word = String::new();
    for c in name.chars() {
        let c = fold_accent(c);
        if c.is_alphanumeric() {
            word.extend(c.to_uppercase());
        } else if !matches!(c, '.' | '\'' | '\u{2019}') {
            flush(&mut word, &mut all);
        }
    }
    flush(&mut word, &mut all);
    let kept: Vec<String> = all
        .iter()
        .filter(|t| !NOT_NAME_TOKENS.contains(&t.as_str()))
        .cloned()
        .collect();
    if kept.is_empty() {
        all
    } else {
        kept
    }
}

/// Words that make a name an organisation's: legal forms and the words funds,
/// managers and holding companies use. A name with one of them is keyed by
/// [`identity_tokens`] with its legal form and fund number kept.
const ORG_WORDS: &[&str] = &[
    "INC",
    "INCORPORATED",
    "LLC",
    "LP",
    "LLLP",
    "LLP",
    "LTD",
    "LIMITED",
    "CORP",
    "CORPORATION",
    "CO",
    "COMPANY",
    "PLC",
    "NV",
    "SA",
    "AG",
    "GMBH",
    "SARL",
    "SCSP",
    "DAC",
    "TRUST",
    "FUND",
    "FUNDS",
    "PARTNERS",
    "PARTNERSHIP",
    "CAPITAL",
    "HOLDINGS",
    "HOLDING",
    "GROUP",
    "MANAGEMENT",
    "ADVISORS",
    "ADVISERS",
    "INVESTMENTS",
    "INVESTMENT",
    "INVESTORS",
    "FOUNDATION",
    "VENTURES",
    "VENTURE",
    "ASSOCIATES",
    "GP",
    "ACQUISITION",
    "EQUITY",
    "SECURITIES",
    "FINANCIAL",
    "BANK",
];

/// Whether a name reads as an organisation's (it has an [`ORG_WORDS`] word).
pub fn is_organisation_name(name: &str) -> bool {
    raw_tokens(name)
        .iter()
        .any(|t| ORG_WORDS.contains(&t.as_str()))
}

fn raw_tokens(name: &str) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    let mut word = String::new();
    for c in name.chars() {
        let c = fold_accent(c);
        if c.is_alphanumeric() {
            word.extend(c.to_uppercase());
        } else if !matches!(c, '.' | '\'' | '\u{2019}') {
            if !word.is_empty() && !all.contains(&word) {
                all.push(std::mem::take(&mut word));
            }
            word.clear();
        }
    }
    if !word.is_empty() && !all.contains(&word) {
        all.push(word);
    }
    all
}

/// The tokens that identify who a name is, for identity keys (registry,
/// name index, holder view). A person's name is [`name_tokens`] (suffixes,
/// honorifics and degrees dropped, so "John A. Smith, Jr." meets "SMITH JOHN
/// A"). An organisation's name keeps its fund number and its legal form,
/// written one way (`L.P.` = `LP`, `Limited` = `LTD`, `Corporation` = `CORP`,
/// `Incorporated` = `INC`, `Company` = `CO`): fund families have siblings
/// that differ only there (Fund II and Fund III, the onshore L.P. and the
/// offshore Ltd., a fund L.P. and its general partner LLC).
pub fn identity_tokens(name: &str) -> Vec<String> {
    if !is_organisation_name(name) {
        return name_tokens(name);
    }
    let mut out: Vec<String> = Vec::new();
    for t in raw_tokens(name) {
        let t = match t.as_str() {
            "LIMITED" => "LTD".to_string(),
            "CORPORATION" => "CORP".to_string(),
            "INCORPORATED" => "INC".to_string(),
            "COMPANY" => "CO".to_string(),
            "THE" => continue,
            _ => t,
        };
        if !out.contains(&t) {
            out.push(t);
        }
    }
    out
}

/// Whether every token of `query` matches a token of `candidate`: equal, or
/// a one-letter query token (an initial) that starts a candidate token.
pub fn tokens_match(query: &[String], candidate: &[String]) -> bool {
    !query.is_empty()
        && query.iter().all(|q| {
            candidate
                .iter()
                .any(|c| c == q || (q.chars().count() == 1 && c.starts_with(q.as_str())))
        })
}

/// First names people use for each other: "Tim Cook" files as "COOK TIMOTHY D".
/// Each row is one name and its short forms; every word of a row stands for
/// all the others (a name can sit in two rows).
const NICKNAMES: &[&[&str]] = &[
    &["WILLIAM", "BILL", "BILLY", "WILL", "WILLIE"],
    &["ROBERT", "BOB", "BOBBY", "ROB", "ROBBIE"],
    &["RICHARD", "RICK", "RICKY", "DICK", "RICH"],
    &["JAMES", "JIM", "JIMMY", "JAMIE"],
    &["JOHN", "JACK", "JOHNNY"],
    &["JOSEPH", "JOE", "JOEY"],
    &["MICHAEL", "MIKE", "MICKEY"],
    &["THOMAS", "TOM", "TOMMY"],
    &["TIMOTHY", "TIM", "TIMMY"],
    &["DANIEL", "DAN", "DANNY"],
    &["DAVID", "DAVE", "DAVEY"],
    &["STEVEN", "STEPHEN", "STEVE"],
    &["CHRISTOPHER", "CHRIS"],
    &["MATTHEW", "MATT"],
    &["NICHOLAS", "NICK"],
    &["ANTHONY", "TONY"],
    &["ANDREW", "ANDY", "DREW"],
    &["EDWARD", "ED", "EDDIE", "TED", "NED"],
    &["THEODORE", "TED", "TEDDY"],
    &["CHARLES", "CHARLIE", "CHUCK", "CHAS"],
    &["HENRY", "HANK", "HARRY"],
    &["GREGORY", "GREG"],
    &["JEFFREY", "JEFF", "GEOFFREY", "GEOFF"],
    &["KENNETH", "KEN", "KENNY"],
    &["LAWRENCE", "LARRY"],
    &["PATRICK", "PAT"],
    &["PETER", "PETE"],
    &["RONALD", "RON", "RONNIE"],
    &["SAMUEL", "SAM", "SAMMY"],
    &["BENJAMIN", "BEN", "BENNY"],
    &["DOUGLAS", "DOUG"],
    &["GERALD", "JERRY", "GERRY"],
    &["JOSHUA", "JOSH"],
    &["PHILIP", "PHILLIP", "PHIL"],
    &["FREDERICK", "FRED", "FREDDIE"],
    &["LEONARD", "LEN", "LENNY"],
    &["WALTER", "WALT"],
    &["EUGENE", "GENE"],
    &["RAYMOND", "RAY"],
    &["ALEXANDER", "ALEX", "AL"],
    &["ZACHARY", "ZACH", "ZACK"],
    &["NATHANIEL", "NATHAN", "NATE"],
    &["ELIZABETH", "LIZ", "BETH", "BETSY", "BETTY", "LIZZIE"],
    &["MARGARET", "PEGGY", "MEG", "MAGGIE", "MARGE"],
    &[
        "KATHERINE",
        "KATHRYN",
        "CATHERINE",
        "KATE",
        "KATIE",
        "KATHY",
        "CATHY",
    ],
    &["JENNIFER", "JEN", "JENNY"],
    &["REBECCA", "BECKY"],
    &["DEBORAH", "DEBBIE", "DEB"],
    &["SUSAN", "SUE", "SUSIE"],
    &["PATRICIA", "PAT", "PATTY", "TRISH"],
    &["VICTORIA", "VICKI", "VICKY"],
    &["CHRISTINE", "CHRISTINA", "CHRIS", "TINA"],
    &["ALBERT", "AL", "BERT"],
    &["DONALD", "DON", "DONNIE"],
    &["GEORGE", "GEORGIE"],
    &["JONATHAN", "JON", "JONNY"],
    &["MAXIMILIAN", "MAX"],
    &["RANDALL", "RANDY"],
    &["TERRENCE", "TERRY"],
    &["VINCENT", "VINCE", "VINNY"],
];

/// The query word and every name that stands for the same first name.
pub fn name_alternatives(token: &str) -> Vec<String> {
    let mut out = vec![token.to_string()];
    for row in NICKNAMES {
        if row.contains(&token) {
            for n in *row {
                if !out.iter().any(|o| o == n) {
                    out.push((*n).to_string());
                }
            }
        }
    }
    out
}

/// [`tokens_match`], but a word may also match a nickname of the same first
/// name ("TIM" finds "TIMOTHY").
pub fn tokens_match_nick(query: &[String], candidate: &[String]) -> bool {
    !query.is_empty()
        && query.iter().all(|q| {
            let alt = name_alternatives(q);
            candidate.iter().any(|c| {
                alt.iter().any(|a| a == c) || (q.chars().count() == 1 && c.starts_with(q.as_str()))
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collapse_key_trims_lowercases_and_collapses_spaces() {
        assert_eq!(
            collapse_key("  Class A\t Common  Stock "),
            "class a common stock"
        );
        assert_ne!(
            collapse_key("Class A Common Stock"),
            collapse_key("Class B Common Stock")
        );
        assert_eq!(collapse_key("   "), "");
    }

    #[test]
    fn nicknames_find_the_formal_first_name() {
        let v = name_tokens;
        assert!(tokens_match_nick(&v("tim cook"), &v("COOK TIMOTHY D")));
        assert!(tokens_match_nick(
            &v("Bill Gates"),
            &v("GATES WILLIAM H III")
        ));
        assert!(tokens_match_nick(&v("William Gates"), &v("GATES BILL")));
        assert!(!tokens_match_nick(&v("Tom Cook"), &v("COOK TIMOTHY D")));
        assert!(!tokens_match(&v("tim cook"), &v("COOK TIMOTHY D")));
        assert_eq!(name_alternatives("ZZZ"), ["ZZZ"]);
        assert!(name_alternatives("TED").contains(&"THEODORE".to_string()));
        assert!(name_alternatives("TED").contains(&"EDWARD".to_string()));
    }

    #[test]
    fn name_tokens_meet_across_orders_and_punctuation() {
        let t = name_tokens;
        assert_eq!(t("SMITH JOHN A"), ["SMITH", "JOHN", "A"]);
        let mut a = t("John A. Smith, Jr.");
        let mut b = t("SMITH JOHN A");
        a.sort();
        b.sort();
        assert_eq!(a, b);
        assert_eq!(t("O'Brien-Gutiérrez"), ["OBRIEN", "GUTIERREZ"]);
        assert_eq!(t("Elliott Associates, L.P."), ["ELLIOTT", "ASSOCIATES"]);
        assert_eq!(t("Dr. Mary Jones MD PhD"), ["MARY", "JONES"]);
        assert_eq!(t("The Co"), ["THE", "CO"], "only dropped words: kept");
        assert_eq!(t("Smith smith SMITH"), ["SMITH"]);
        assert!(t("  ,. ").is_empty());
    }

    #[test]
    fn organisations_keep_fund_number_and_legal_form_people_do_not() {
        let k = |s: &str| {
            let mut v = identity_tokens(s);
            v.sort();
            v.join(" ")
        };
        // Fund generations and legal forms stay apart.
        assert_ne!(
            k("Lightyear Fund III GP, L.P."),
            k("Lightyear Fund II GP, L.P.")
        );
        assert_ne!(k("Snow Phipps Group LLC"), k("Snow Phipps Group LP"));
        assert_ne!(
            k("Basswood Financial Fund, L.P."),
            k("Basswood Financial Fund, Ltd.")
        );
        assert_ne!(
            k("ARCH Venture Partners XIII, L.P."),
            k("ARCH Venture Partners XIII, LLC")
        );
        // One form written several ways is one form.
        assert_eq!(k("Elliott Associates, L.P."), k("ELLIOTT ASSOCIATES LP"));
        assert_eq!(k("Acme Holdings Limited"), k("ACME HOLDINGS LTD."));
        assert_eq!(k("The Acme Corporation"), k("ACME CORP"));
        assert_eq!(k("DKRT Investments Corp."), k("DKRT INVESTMENTS CORP"));
        // People: suffixes still dropped, order free.
        assert_eq!(k("John A. Smith, Jr."), k("SMITH JOHN A"));
        assert_eq!(
            identity_tokens("Robert P. Jornayvaz III"),
            name_tokens("Robert P. Jornayvaz III")
        );
        assert!(is_organisation_name("Michael D. Goldberg Family Trust"));
        assert!(!is_organisation_name("Goldberg Michael D"));
    }

    #[test]
    fn query_tokens_match_whole_tokens_or_initials() {
        let v = name_tokens;
        assert!(tokens_match(&v("john smith"), &v("SMITH JOHN A")));
        assert!(tokens_match(&v("J Smith"), &v("SMITH JOHN A")));
        assert!(
            !tokens_match(&v("Jo Smith"), &v("SMITH JOHN A")),
            "only one letter is an initial"
        );
        assert!(!tokens_match(&v("john smithers"), &v("SMITH JOHN A")));
        assert!(!tokens_match(&[], &v("SMITH JOHN")));
    }

    #[test]
    fn flags() {
        for yes in ["1", "true", "Y", " yes ", "TRUE"] {
            assert_eq!(parse_flag(yes), Some(true), "{yes:?}");
        }
        for no in ["0", "false", "n", "No"] {
            assert_eq!(parse_flag(no), Some(false), "{no:?}");
        }
        for neither in ["", "maybe", "2", "t"] {
            assert_eq!(parse_flag(neither), None, "{neither:?}");
        }
    }

    #[test]
    fn decimals_as_forms_write_them() {
        assert_eq!(parse_decimal("1,250,000.00"), Some(1_250_000.0));
        assert_eq!(parse_decimal(" $12.8125 "), Some(12.8125));
        assert_eq!(parse_decimal("5.4%"), Some(5.4));
        assert_eq!(parse_decimal("-3"), Some(-3.0));
        for bad in ["", "  ", "n/a", "lots", "NaN", "inf", "1.2.3"] {
            assert_eq!(parse_decimal(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn entities() {
        assert_eq!(entity_char("amp"), Some('&'));
        assert_eq!(entity_char("#8217"), Some('\u{2019}'));
        assert_eq!(entity_char("#x41"), Some('A'));
        assert_eq!(entity_char("#X41"), Some('A'));
        assert_eq!(entity_char("nbsp"), None, "not an XML entity");
        assert_eq!(entity_char("#xZZ"), None);
        assert_eq!(
            decode_entities_lenient("A &amp; B &lt;c&gt; &quot;d&quot; &#8217; &#x41; &nbsp;x"),
            "A & B <c> \"d\" \u{2019} A  x"
        );
        assert_eq!(
            decode_entities_lenient("fish & chips &unknown; &#zzz;"),
            "fish & chips &unknown; &#zzz;"
        );
    }

    #[test]
    fn sidecar_key_values() {
        let text =
            "accession = 0001-26-000001\nform=4\nknown_on=\nno equals sign\nurl=https://x/y?a=b\n";
        let pairs: Vec<_> = key_values(text).collect();
        assert_eq!(
            pairs,
            [
                ("accession", "0001-26-000001"),
                ("form", "4"),
                ("url", "https://x/y?a=b")
            ]
        );
    }

    #[test]
    fn tag_ends_skip_quoted_greater_than_signs() {
        assert_eq!(tag_end("<a b=\"x>y\">rest"), Some(10));
        assert_eq!(tag_end("<a b='>'/>"), Some(9));
        assert_eq!(tag_end("<br>"), Some(3));
        assert_eq!(tag_end("<never closed"), None);
    }
}
