//! The rendered cover page of a 10-Q, 10-K, 20-F or 40-F (`R1.htm` in the
//! filing's folder, "Cover" or "Document and Entity Information"): the
//! shares outstanding as the company wrote them, one row per share class.
//!
//! The XBRL frames and company-concept APIs leave out facts with
//! dimensions, so a company that reports its count per class (Meta: Class
//! A and Class B; Berkshire, Comcast, UPS) has no count there. The rendered
//! page has every class: each `dei:EntityCommonStockSharesOutstanding` row,
//! under its class heading, with its value in a `nump` cell.

/// The shares outstanding on one cover page.
#[derive(Debug, Clone, PartialEq)]
pub struct CoverShares {
    /// All classes added together.
    pub total: f64,
    /// Each row's value, in page order (one per class).
    pub rows: Vec<f64>,
    /// The latest date in the column headings (`YYYY-MM-DD`): the cover
    /// count's date as a rule.
    pub as_of: Option<String>,
}

const ROW_MARK: &str = "defref_dei_EntityCommonStockSharesOutstanding'";

/// Reads the shares outstanding from a rendered cover page, or `None` when
/// the page has no such row (not a cover page, or no count given).
pub fn parse_cover_shares(html: &str) -> Option<CoverShares> {
    let scale = heading_scale(html);
    let mut rows = Vec::new();
    let mut from = 0;
    while let Some(rel) = html[from..].find(ROW_MARK) {
        let at = from + rel;
        from = at + ROW_MARK.len();
        let end = html[from..].find("</tr>").map_or(html.len(), |e| from + e);
        // The last number in the row: the latest column.
        let row = &html[from..end];
        let mut value = None;
        let mut i = 0;
        while let Some(r) = row[i..].find("class=\"nump\">") {
            let s = i + r + "class=\"nump\">".len();
            let e = row[s..].find('<').map_or(row.len(), |e| s + e);
            if let Some(v) = number(&row[s..e]) {
                value = Some(v);
            }
            i = e;
        }
        if let Some(v) = value {
            rows.push(v * scale);
        }
        from = end;
    }
    if rows.is_empty() {
        return None;
    }
    Some(CoverShares {
        total: rows.iter().sum(),
        rows,
        as_of: latest_heading_date(html),
    })
}

/// `2,214,472,367` -> 2214472367; anything else -> None.
fn number(text: &str) -> Option<f64> {
    let t: String = text.trim().chars().filter(|c| *c != ',').collect();
    let t = t.trim_start_matches('$');
    if t.is_empty() || !t.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return None;
    }
    t.parse().ok()
}

/// "Cover - shares in Thousands" and the like.
fn heading_scale(html: &str) -> f64 {
    let head = html.find("class=\"tl\"").map_or("", |at| {
        let end = html[at..].find("</th>").map_or(html.len(), |e| at + e);
        &html[at..end]
    });
    let h = head.to_ascii_lowercase();
    if h.contains("shares in billions") {
        1e9
    } else if h.contains("shares in millions") {
        1e6
    } else if h.contains("shares in thousands") {
        1e3
    } else {
        1.0
    }
}

/// The latest `Mon. DD, YYYY` date in the column headings.
fn latest_heading_date(html: &str) -> Option<String> {
    const M: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let mut best: Option<String> = None;
    let mut from = 0;
    while let Some(rel) = html[from..].find("<th class=\"th\"><div>") {
        let s = from + rel + "<th class=\"th\"><div>".len();
        let e = html[s..].find('<').map_or(html.len(), |e| s + e);
        from = e;
        let text = html[s..e].trim().to_ascii_lowercase();
        let mut parts = text.split_whitespace();
        let (Some(mon), Some(day), Some(year)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        let Some(m) = M.iter().position(|x| mon.starts_with(x)) else {
            continue;
        };
        let (Ok(d), Ok(y)) = (
            day.trim_end_matches(',').parse::<u32>(),
            year.parse::<i32>(),
        ) else {
            continue;
        };
        if !(1..=31).contains(&d) {
            continue;
        }
        let date = format!("{y:04}-{:02}-{d:02}", m + 1);
        if best.as_ref().is_none_or(|b| date > *b) {
            best = Some(date);
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(value: &str) -> String {
        format!(
            "<tr class=\"re\"><td class=\"pl\"><a onclick=\"Show.showAR( this, 'defref_dei_EntityCommonStockSharesOutstanding', window );\">Entity Common Stock, Shares Outstanding</a></td>\n<td class=\"text\">&#160;<span></span></td>\n<td class=\"nump\">{value}<span></span>\n</td>\n</tr>"
        )
    }

    fn page(scale: &str, rows: &[&str]) -> String {
        let mut html = format!(
            "<table class=\"report\"><tr><th class=\"tl\" colspan=\"1\" rowspan=\"2\"><div><strong>Cover Page - shares{scale}<br></strong></div></th><th class=\"th\">9 Months Ended</th></tr>\n<tr><th class=\"th\"><div>Sep. 30, 2026</div></th><th class=\"th\"><div>Oct. 16, 2026</div></th></tr>\n<tr class=\"re\"><td class=\"pl\"><a onclick=\"Show.showAR( this, 'defref_dei_EntityRegistrantName', window );\">Entity Registrant Name</a></td><td class=\"text\">Invented Widgets Inc</td></tr>\n"
        );
        for r in rows {
            html.push_str("<tr class=\"rh\"><td class=\"pl\">Common Class A</td></tr>\n");
            html.push_str(&row(r));
        }
        html.push_str("</table>");
        html
    }

    #[test]
    fn adds_up_every_class() {
        let c = parse_cover_shares(&page("", &["1,000,000", "250,500"])).unwrap();
        assert_eq!(c.rows, [1_000_000.0, 250_500.0]);
        assert_eq!(c.total, 1_250_500.0);
        assert_eq!(c.as_of.as_deref(), Some("2026-10-16"));
    }

    #[test]
    fn applies_the_heading_scale() {
        let c = parse_cover_shares(&page(" in Thousands", &["4,321"])).unwrap();
        assert_eq!(c.total, 4_321_000.0);
    }

    #[test]
    fn no_count_no_answer() {
        assert!(parse_cover_shares("<table><tr><td>Balance sheet</td></tr></table>").is_none());
        assert!(
            parse_cover_shares(&page("", &["&#160;"])).is_none(),
            "an empty cell is no count"
        );
    }

    /// A real cover page, when `OE_COVER_PAGE` names one (never committed).
    #[test]
    #[ignore = "needs OE_COVER_PAGE"]
    fn reads_a_real_cover_page() {
        let path = std::env::var("OE_COVER_PAGE").expect("OE_COVER_PAGE");
        let html = std::fs::read_to_string(path).unwrap();
        let c = parse_cover_shares(&html).expect("a count");
        println!("rows {:?} total {} as of {:?}", c.rows, c.total, c.as_of);
        assert!(c.total > 0.0);
    }
}
