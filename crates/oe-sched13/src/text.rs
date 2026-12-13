//! Schedule 13D filings from before the XML era (`research.sc13d_text@1`):
//! the complete submission text file (`edgar/data/<cik>/<accession>.txt`)
//! read into its header facts and the main document as plain text. HTML is
//! reduced to text (block tags become line breaks, table cells are separated
//! by ` | `), so a reader and an extractor see the same words.

/// One pre-XML Schedule 13D submission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextFiling {
    pub accession: String,
    /// `CONFORMED SUBMISSION TYPE` (`SC 13D`, `SC 13D/A`).
    pub form: String,
    /// `<ACCEPTANCE-DATETIME>` as written (US Eastern, `YYYYMMDDHHMMSS`).
    pub accepted_eastern: String,
    pub subject_cik: Option<u64>,
    pub filed_by_ciks: Vec<u64>,
    /// The main document as plain text (empty when it has no readable text,
    /// such as a PDF-only filing).
    pub body: String,
}

/// Reads a complete submission text file. `None` when it has no SGML header.
pub fn read_submission(raw: &str) -> Option<TextFiling> {
    let header_end = raw.find("</SEC-HEADER>")?;
    let header = &raw[..header_end];
    let value = |label: &str| {
        header
            .lines()
            .find_map(|l| l.trim().strip_prefix(label))
            .map(|v| v.trim().to_string())
    };
    let accepted = header
        .lines()
        .find_map(|l| l.trim().strip_prefix("<ACCEPTANCE-DATETIME>"))
        .map(|v| v.trim().to_string())
        .unwrap_or_default();
    let section_cik = |name: &str| -> Vec<u64> {
        header
            .split(name)
            .skip(1)
            .filter_map(|chunk| {
                chunk
                    .lines()
                    .find_map(|l| l.trim().strip_prefix("CENTRAL INDEX KEY:"))
                    .and_then(|v| v.trim().parse().ok())
            })
            .collect()
    };
    let form = value("CONFORMED SUBMISSION TYPE:").unwrap_or_default();
    let main = documents(&raw[header_end..])
        .into_iter()
        .find(|d| d.kind.eq_ignore_ascii_case(&form) || d.kind.starts_with("SC 13D"))
        .map(|d| d.text)
        .unwrap_or_default();
    Some(TextFiling {
        accession: value("ACCESSION NUMBER:").unwrap_or_default(),
        form,
        accepted_eastern: accepted,
        subject_cik: section_cik("SUBJECT COMPANY:").into_iter().next(),
        filed_by_ciks: section_cik("FILED BY:"),
        body: main,
    })
}

struct Document {
    kind: String,
    text: String,
}

fn documents(s: &str) -> Vec<Document> {
    s.split("<DOCUMENT>")
        .skip(1)
        .map(|chunk| {
            let chunk = chunk.split("</DOCUMENT>").next().unwrap_or(chunk);
            let kind = chunk
                .lines()
                .find_map(|l| l.trim().strip_prefix("<TYPE>"))
                .unwrap_or("")
                .trim()
                .to_string();
            let inner = match (chunk.find("<TEXT>"), chunk.rfind("</TEXT>")) {
                (Some(a), Some(b)) if b > a => &chunk[a + 6..b],
                _ => "",
            };
            let text = if inner.trim_start().starts_with("<PDF>") || inner.contains("\nbegin 6") {
                String::new()
            } else {
                plain_text(inner)
            };
            Document { kind, text }
        })
        .collect()
}

/// HTML or plain text reduced to plain text lines.
pub fn plain_text(s: &str) -> String {
    let lower = s.to_ascii_lowercase();
    let html = ["<html", "<table", "<p>", "<p ", "<div", "<br", "<font"]
        .iter()
        .any(|t| lower.contains(t));
    let text = if html { strip_tags(s) } else { s.to_string() };
    let mut out = String::with_capacity(text.len());
    let mut blank = 0;
    for line in text.lines() {
        let line = line.replace(['\u{a0}', '\t'], " ");
        let words: Vec<&str> = line.split_whitespace().collect();
        if words.is_empty() || words.iter().all(|w| *w == "|") {
            blank += 1;
            if blank <= 1 {
                out.push('\n');
            }
            continue;
        }
        blank = 0;
        out.push_str(words.join(" ").trim_matches(|c| c == '|' || c == ' '));
        out.push('\n');
    }
    out
}

const BLOCK_TAGS: &[&str] = &[
    "p", "div", "br", "tr", "li", "h1", "h2", "h3", "h4", "h5", "h6", "table", "center", "hr",
    "ul", "ol", "pre",
];

fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(lt) = rest.find('<') {
        out.push_str(&decode(&rest[..lt]));
        let after = &rest[lt + 1..];
        let Some(gt) = after.find('>') else {
            out.push_str(&decode(&rest[lt..]));
            rest = "";
            break;
        };
        let tag = &after[..gt];
        let name: String = tag
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();
        rest = &after[gt + 1..];
        if (name == "script" || name == "style") && !tag.starts_with('/') {
            let close = format!("</{name}");
            let lower = rest.to_ascii_lowercase();
            rest = match lower.find(&close) {
                Some(i) => &rest[i..],
                None => "",
            };
            continue;
        }
        if BLOCK_TAGS.contains(&name.as_str()) {
            out.push('\n');
        } else if (name == "td" || name == "th") && !tag.starts_with('/') {
            out.push_str(" | ");
        }
    }
    out.push_str(&decode(rest));
    out
}

fn decode(s: &str) -> String {
    let s = s.replace(['\r', '\n'], " ");
    oe_core::text::decode_entities_lenient(&s)
        .replace("&nbsp;", " ")
        .replace("&#160;", " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUBMISSION: &str = "<SEC-DOCUMENT>0000000000-15-000001.txt : 20150105
<SEC-HEADER>0000000000-15-000001.hdr.sgml : 20150105
<ACCEPTANCE-DATETIME>20150105163012
ACCESSION NUMBER:\t\t0000000000-15-000001
CONFORMED SUBMISSION TYPE:\tSC 13D
SUBJECT COMPANY:

\tCOMPANY DATA:
\t\tCOMPANY CONFORMED NAME:\t\t\tWIDGET CORP
\t\tCENTRAL INDEX KEY:\t\t\t0000000042

FILED BY:

\tCOMPANY DATA:
\t\tCOMPANY CONFORMED NAME:\t\t\tEXAMPLE FUND LP
\t\tCENTRAL INDEX KEY:\t\t\t0000000077
</SEC-HEADER>
<DOCUMENT>
<TYPE>SC 13D
<TEXT>
<html><body><p>SCHEDULE&nbsp;13D</p><table><tr><td>(13)</td><td>Percent of class: 6.2%</td></tr></table>
<script>ignored()</script><div>Item 4. Purpose &amp; plans</div></body></html>
</TEXT>
</DOCUMENT>
<DOCUMENT>
<TYPE>EX-99.1
<TEXT>
exhibit
</TEXT>
</DOCUMENT>
";

    #[test]
    fn header_and_main_document_are_read() {
        let f = read_submission(SUBMISSION).unwrap();
        assert_eq!(f.accession, "0000000000-15-000001");
        assert_eq!(f.form, "SC 13D");
        assert_eq!(f.accepted_eastern, "20150105163012");
        assert_eq!(f.subject_cik, Some(42));
        assert_eq!(f.filed_by_ciks, vec![77]);
        assert!(f.body.contains("SCHEDULE 13D"), "{}", f.body);
        assert!(
            f.body.contains("(13) | Percent of class: 6.2%"),
            "{}",
            f.body
        );
        assert!(f.body.contains("Item 4. Purpose & plans"));
        assert!(!f.body.contains("ignored"));
        assert!(!f.body.contains("exhibit"));
    }

    #[test]
    fn plain_text_is_kept_and_tidied() {
        assert_eq!(plain_text("a   b\n\n\n\nc\n"), "a b\n\nc\n");
    }
}
