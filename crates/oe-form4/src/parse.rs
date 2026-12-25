//! Turns ownership-document tokens into [`OwnershipDocument`] values.
//!
//! The parser walks the token stream with a stack of open element names and
//! matches on the end of that path, so unknown elements are skipped safely
//! and footnote references inside values are ignored.

use oe_core::text::{parse_decimal, parse_flag as flag};
use oe_core::xml::{tokenize, Token, XmlError};
use oe_core::{
    AcquiredDisposed, Cik, Date, Holding, Issuer, OwnershipDocument, OwnershipNature, Relationship,
    ReportingOwner, Transaction, TransactionCode,
};
use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub enum ParseError {
    Xml(XmlError),
    NotAnOwnershipDocument,
    Missing(&'static str),
    Invalid { field: &'static str, value: String },
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParseError::Xml(e) => write!(f, "{e}"),
            ParseError::NotAnOwnershipDocument => {
                f.write_str("root element is not <ownershipDocument>")
            }
            ParseError::Missing(field) => write!(f, "missing required field: {field}"),
            ParseError::Invalid { field, value } => write!(f, "invalid {field}: {value:?}"),
        }
    }
}

impl std::error::Error for ParseError {}

impl From<XmlError> for ParseError {
    fn from(e: XmlError) -> Self {
        ParseError::Xml(e)
    }
}

#[derive(Default)]
struct OwnerBuilder {
    cik: Option<String>,
    name: Option<String>,
    relationship: Relationship,
}

#[derive(Default)]
struct TxnBuilder {
    is_derivative: bool,
    security_title: Option<String>,
    date: Option<String>,
    code: Option<String>,
    shares: Option<String>,
    price: Option<String>,
    acquired_disposed: Option<String>,
    shares_after: Option<String>,
    ownership: Option<String>,
    nature_of_ownership: Option<String>,
}

#[derive(Default)]
struct HoldingBuilder {
    is_derivative: bool,
    security_title: Option<String>,
    shares: Option<String>,
    ownership: Option<String>,
    nature_of_ownership: Option<String>,
}

#[derive(Default)]
struct DocBuilder {
    document_type: Option<String>,
    period_of_report: Option<String>,
    date_of_original_submission: Option<String>,
    aff_10b5_1: Option<String>,
    not_subject_to_section16: Option<String>,
    issuer_cik: Option<String>,
    issuer_name: Option<String>,
    issuer_ticker: Option<String>,
    owners: Vec<OwnerBuilder>,
    transactions: Vec<TxnBuilder>,
    holdings: Vec<HoldingBuilder>,
}

/// Parses one ownership document (the `.xml` file of a Form 3, 4 or 5).
pub fn parse(xml: &str) -> Result<OwnershipDocument, ParseError> {
    let tokens = tokenize(xml)?;
    if !matches!(tokens.first(), Some(Token::Start("ownershipDocument"))) {
        return Err(ParseError::NotAnOwnershipDocument);
    }

    let mut doc = DocBuilder::default();
    let mut stack: Vec<&str> = Vec::new();
    let mut text_buf: Vec<String> = Vec::new();
    let mut owner: Option<OwnerBuilder> = None;
    let mut txn: Option<TxnBuilder> = None;
    let mut holding: Option<HoldingBuilder> = None;

    for token in &tokens {
        match token {
            Token::Start(name) => {
                stack.push(name);
                text_buf.push(String::new());
                match *name {
                    "reportingOwner" => owner = Some(OwnerBuilder::default()),
                    "nonDerivativeTransaction" => txn = Some(TxnBuilder::default()),
                    "derivativeTransaction" => {
                        txn = Some(TxnBuilder {
                            is_derivative: true,
                            ..TxnBuilder::default()
                        })
                    }
                    "nonDerivativeHolding" => holding = Some(HoldingBuilder::default()),
                    "derivativeHolding" => {
                        holding = Some(HoldingBuilder {
                            is_derivative: true,
                            ..HoldingBuilder::default()
                        })
                    }
                    _ => {}
                }
            }
            Token::End(name) => {
                if let Some(text) = text_buf.pop() {
                    if !text.is_empty() {
                        if let Some(t) = txn.as_mut() {
                            assign_txn(t, &stack, Some(text));
                        } else if let Some(h) = holding.as_mut() {
                            assign_holding(h, &stack, Some(text));
                        } else if let Some(o) = owner.as_mut() {
                            assign_owner(o, &stack, &text);
                        } else {
                            assign_doc(&mut doc, &stack, Some(text));
                        }
                    }
                }
                stack.pop();
                match *name {
                    "reportingOwner" => doc.owners.extend(owner.take()),
                    "nonDerivativeTransaction" | "derivativeTransaction" => {
                        doc.transactions.extend(txn.take())
                    }
                    "nonDerivativeHolding" | "derivativeHolding" => {
                        doc.holdings.extend(holding.take())
                    }
                    _ => {}
                }
            }
            Token::Empty(_) => {}
            Token::Text(text) => {
                if let Some(buf) = text_buf.last_mut() {
                    buf.push_str(text);
                }
            }
        }
    }

    build(doc)
}

fn ends_with(stack: &[&str], suffix: &[&str]) -> bool {
    stack.len() >= suffix.len() && stack[stack.len() - suffix.len()..] == *suffix
}

fn assign_doc(doc: &mut DocBuilder, stack: &[&str], value: Option<String>) {
    // Top-level fields sit directly under the root.
    if stack.len() == 2 {
        match stack[1] {
            "documentType" => doc.document_type = value,
            "periodOfReport" => doc.period_of_report = value,
            "dateOfOriginalSubmission" => doc.date_of_original_submission = value,
            "aff10b5One" => doc.aff_10b5_1 = value,
            "notSubjectToSection16" => doc.not_subject_to_section16 = value,
            _ => {}
        }
    } else if ends_with(stack, &["issuer", "issuerCik"]) {
        doc.issuer_cik = value;
    } else if ends_with(stack, &["issuer", "issuerName"]) {
        doc.issuer_name = value;
    } else if ends_with(stack, &["issuer", "issuerTradingSymbol"]) {
        doc.issuer_ticker = value;
    }
}

fn assign_owner(o: &mut OwnerBuilder, stack: &[&str], text: &str) {
    let rel = &mut o.relationship;
    let last = stack.last().copied().unwrap_or("");
    if ends_with(stack, &["reportingOwnerId", last]) {
        match last {
            "rptOwnerCik" => o.cik = Some(text.to_string()),
            "rptOwnerName" => o.name = Some(text.to_string()),
            _ => {}
        }
    } else if ends_with(stack, &["reportingOwnerRelationship", last]) {
        match last {
            "isDirector" => rel.is_director = flag(text).unwrap_or(false),
            "isOfficer" => rel.is_officer = flag(text).unwrap_or(false),
            "isTenPercentOwner" => rel.is_ten_percent_owner = flag(text).unwrap_or(false),
            "isOther" => rel.is_other = flag(text).unwrap_or(false),
            "officerTitle" => rel.officer_title = Some(text.to_string()),
            _ => {}
        }
    }
}

fn assign_txn(t: &mut TxnBuilder, stack: &[&str], value: Option<String>) {
    let slot = if ends_with(stack, &["securityTitle", "value"]) {
        &mut t.security_title
    } else if ends_with(stack, &["transactionDate", "value"]) {
        &mut t.date
    } else if ends_with(stack, &["transactionCoding", "transactionCode"]) {
        &mut t.code
    } else if ends_with(stack, &["transactionAmounts", "transactionShares", "value"]) {
        &mut t.shares
    } else if ends_with(
        stack,
        &["transactionAmounts", "transactionPricePerShare", "value"],
    ) {
        &mut t.price
    } else if ends_with(stack, &["transactionAcquiredDisposedCode", "value"]) {
        &mut t.acquired_disposed
    } else if ends_with(stack, &["sharesOwnedFollowingTransaction", "value"]) {
        &mut t.shares_after
    } else if ends_with(stack, &["directOrIndirectOwnership", "value"]) {
        &mut t.ownership
    } else if ends_with(stack, &["natureOfOwnership", "value"]) {
        &mut t.nature_of_ownership
    } else {
        return;
    };
    *slot = value;
}

fn assign_holding(h: &mut HoldingBuilder, stack: &[&str], value: Option<String>) {
    let slot = if ends_with(stack, &["securityTitle", "value"]) {
        &mut h.security_title
    } else if ends_with(stack, &["sharesOwnedFollowingTransaction", "value"]) {
        &mut h.shares
    } else if ends_with(stack, &["directOrIndirectOwnership", "value"]) {
        &mut h.ownership
    } else if ends_with(stack, &["natureOfOwnership", "value"]) {
        &mut h.nature_of_ownership
    } else {
        return;
    };
    *slot = value;
}

fn clean_opt(s: Option<String>) -> Option<String> {
    s.map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

/// SEC filings write booleans as `1`/`0` or `true`/`false`.
fn number(field: &'static str, s: Option<String>) -> Result<Option<f64>, ParseError> {
    match s {
        None => Ok(None),
        Some(raw) => parse_decimal(&raw)
            .map(Some)
            .ok_or(ParseError::Invalid { field, value: raw }),
    }
}

fn date(field: &'static str, s: &str) -> Result<Date, ParseError> {
    s.parse().map_err(|_| ParseError::Invalid {
        field,
        value: s.to_string(),
    })
}

fn cik(field: &'static str, s: &str) -> Result<Cik, ParseError> {
    s.parse().map_err(|_| ParseError::Invalid {
        field,
        value: s.to_string(),
    })
}

fn build(doc: DocBuilder) -> Result<OwnershipDocument, ParseError> {
    let issuer = Issuer {
        cik: cik(
            "issuerCik",
            doc.issuer_cik
                .as_deref()
                .ok_or(ParseError::Missing("issuerCik"))?,
        )?,
        name: doc.issuer_name.unwrap_or_default(),
        ticker: doc.issuer_ticker.filter(|t| !t.is_empty() && t != "NONE"),
    };

    let mut owners = Vec::with_capacity(doc.owners.len());
    for o in doc.owners {
        owners.push(ReportingOwner {
            cik: cik(
                "rptOwnerCik",
                o.cik.as_deref().ok_or(ParseError::Missing("rptOwnerCik"))?,
            )?,
            name: o.name.unwrap_or_default(),
            relationship: o.relationship,
        });
    }
    if owners.is_empty() {
        return Err(ParseError::Missing("reportingOwner"));
    }

    let mut transactions = Vec::with_capacity(doc.transactions.len());
    for t in doc.transactions {
        let acquired_disposed = match t.acquired_disposed.as_deref() {
            Some("A") => Some(AcquiredDisposed::Acquired),
            Some("D") => Some(AcquiredDisposed::Disposed),
            Some(other) => {
                return Err(ParseError::Invalid {
                    field: "transactionAcquiredDisposedCode",
                    value: other.to_string(),
                })
            }
            None => None,
        };
        let ownership = match t.ownership.as_deref() {
            Some("D") => Some(OwnershipNature::Direct),
            Some("I") => Some(OwnershipNature::Indirect),
            _ => None,
        };
        transactions.push(Transaction {
            is_derivative: t.is_derivative,
            security_title: t.security_title.unwrap_or_default().trim().to_string(),
            date: date(
                "transactionDate",
                t.date
                    .as_deref()
                    .ok_or(ParseError::Missing("transactionDate"))?,
            )?,
            // EDGAR accepts a transaction with no <transactionCoding> at all
            // (LSI Industries 0000892251-26-000141); the SEC's own bulk data
            // leaves the code empty. Keep the row with an empty code: no
            // rule treats it as a purchase or a sale.
            code: TransactionCode::parse(t.code.as_deref().unwrap_or("")),
            shares: number("transactionShares", t.shares)?,
            price_per_share: number("transactionPricePerShare", t.price)?,
            acquired_disposed,
            shares_owned_after: number("sharesOwnedFollowingTransaction", t.shares_after)?,
            ownership,
            nature_of_ownership: clean_opt(t.nature_of_ownership),
        });
    }

    let mut holdings = Vec::with_capacity(doc.holdings.len());
    for h in doc.holdings {
        let ownership = match h.ownership.as_deref() {
            Some("D") => Some(OwnershipNature::Direct),
            Some("I") => Some(OwnershipNature::Indirect),
            _ => None,
        };
        holdings.push(Holding {
            is_derivative: h.is_derivative,
            security_title: h.security_title.unwrap_or_default().trim().to_string(),
            // A badly written share count on a holding row must not reject a
            // filing that parsed before holdings were read: treat it as unstated.
            shares: h.shares.as_deref().and_then(parse_decimal),
            ownership,
            nature_of_ownership: clean_opt(h.nature_of_ownership),
        });
    }

    Ok(OwnershipDocument {
        document_type: doc
            .document_type
            .ok_or(ParseError::Missing("documentType"))?,
        period_of_report: doc
            .period_of_report
            .as_deref()
            .map(|s| date("periodOfReport", s))
            .transpose()?,
        date_of_original_submission: doc
            .date_of_original_submission
            .as_deref()
            .map(|s| date("dateOfOriginalSubmission", s))
            .transpose()?,
        issuer,
        owners,
        aff_10b5_1: doc.aff_10b5_1.as_deref().and_then(flag),
        not_subject_to_section16: doc.not_subject_to_section16.as_deref().and_then(flag),
        transactions,
        holdings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> String {
        let path = format!(
            "{}/../../fixtures/form4/synthetic/{name}",
            env!("CARGO_MANIFEST_DIR")
        );
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    #[test]
    fn parses_a_plain_purchase() {
        let doc = parse(&fixture("01_director_a_buy.xml")).unwrap();
        assert_eq!(doc.document_type, "4");
        assert_eq!(doc.issuer.cik, Cik(9_999_901));
        assert_eq!(doc.issuer.ticker.as_deref(), Some("SYNW"));
        assert_eq!(doc.aff_10b5_1, Some(false));
        assert_eq!(doc.owners.len(), 1);
        assert!(doc.owners[0].relationship.is_director);
        let t = &doc.transactions[0];
        assert!(t.is_open_market_purchase());
        assert_eq!(t.shares, Some(10_000.0));
        assert_eq!(t.value(), Some(125_000.0));
        assert_eq!(t.date, Date::from_ymd(2026, 3, 2).unwrap());
    }

    #[test]
    fn handles_footnotes_entities_and_holdings() {
        let doc = parse(&fixture("02_ceo_buy_with_footnotes.xml")).unwrap();
        assert_eq!(doc.owners[0].name, "Officer Bravo & Family");
        let rel = &doc.owners[0].relationship;
        assert!(rel.is_director && rel.is_officer);
        assert_eq!(
            rel.officer_title.as_deref(),
            Some("Chief Executive Officer")
        );
        // The holding row is kept separately from transactions.
        assert_eq!(doc.transactions.len(), 1);
        let t = &doc.transactions[0];
        assert_eq!(t.security_title, "Common Stock");
        assert_eq!(t.price_per_share, Some(12.8125));
        assert_eq!(t.ownership, Some(OwnershipNature::Indirect));
        assert_eq!(t.nature_of_ownership.as_deref(), Some("By family trust"));
        assert_eq!(doc.holdings.len(), 1);
        let h = &doc.holdings[0];
        assert!(!h.is_derivative);
        assert_eq!(h.security_title, "Common Stock");
        assert_eq!(h.shares, Some(5000.0));
        assert_eq!(h.ownership, Some(OwnershipNature::Direct));
        assert_eq!(h.nature_of_ownership, None);
    }

    #[test]
    fn parses_value_only_and_derivative_holdings() {
        let xml = r#"<ownershipDocument>
            <documentType>3</documentType>
            <periodOfReport>2026-04-01</periodOfReport>
            <issuer><issuerCik>1</issuerCik><issuerName>Example Co</issuerName></issuer>
            <reportingOwner>
                <reportingOwnerId><rptOwnerCik>2</rptOwnerCik><rptOwnerName>Owner</rptOwnerName></reportingOwnerId>
                <reportingOwnerRelationship><isDirector>1</isDirector></reportingOwnerRelationship>
            </reportingOwner>
            <nonDerivativeTable>
                <nonDerivativeHolding>
                    <securityTitle><value>Class A Common</value></securityTitle>
                    <postTransactionAmounts>
                        <valueOwnedFollowingTransaction><value>250000</value></valueOwnedFollowingTransaction>
                    </postTransactionAmounts>
                    <ownershipNature>
                        <directOrIndirectOwnership><value>I</value></directOrIndirectOwnership>
                        <natureOfOwnership><value>By 401(k) Plan</value></natureOfOwnership>
                    </ownershipNature>
                </nonDerivativeHolding>
            </nonDerivativeTable>
            <derivativeTable>
                <derivativeHolding>
                    <securityTitle><value>Stock Option</value></securityTitle>
                    <ownershipNature>
                        <directOrIndirectOwnership><value>D</value></directOrIndirectOwnership>
                    </ownershipNature>
                </derivativeHolding>
            </derivativeTable>
        </ownershipDocument>"#;
        let doc = parse(xml).unwrap();
        assert!(doc.transactions.is_empty());
        assert_eq!(doc.holdings.len(), 2);
        assert_eq!(doc.holdings[0].shares, None);
        assert_eq!(
            doc.holdings[0].nature_of_ownership.as_deref(),
            Some("By 401(k) Plan")
        );
        assert!(doc.holdings[1].is_derivative);
        assert_eq!(doc.holdings[1].shares, None);
    }

    #[test]
    fn bad_share_number_in_holding_is_ignored_but_rejected_in_trade() {
        let holding_xml = r#"<ownershipDocument>
            <documentType>4</documentType>
            <periodOfReport>2026-04-01</periodOfReport>
            <issuer><issuerCik>1</issuerCik><issuerName>Example Co</issuerName></issuer>
            <reportingOwner>
                <reportingOwnerId><rptOwnerCik>2</rptOwnerCik><rptOwnerName>Owner</rptOwnerName></reportingOwnerId>
                <reportingOwnerRelationship><isDirector>1</isDirector></reportingOwnerRelationship>
            </reportingOwner>
            <nonDerivativeTable>
                <nonDerivativeHolding>
                    <securityTitle><value>Common Stock</value></securityTitle>
                    <postTransactionAmounts>
                        <sharesOwnedFollowingTransaction><value>See footnote 1</value></sharesOwnedFollowingTransaction>
                    </postTransactionAmounts>
                    <ownershipNature>
                        <directOrIndirectOwnership><value>I</value></directOrIndirectOwnership>
                        <natureOfOwnership><value>By Trust</value></natureOfOwnership>
                    </ownershipNature>
                </nonDerivativeHolding>
            </nonDerivativeTable>
        </ownershipDocument>"#;
        let doc = parse(holding_xml).unwrap();
        assert_eq!(doc.holdings.len(), 1);
        assert_eq!(doc.holdings[0].shares, None);

        let trade_xml = r#"<ownershipDocument>
            <documentType>4</documentType>
            <periodOfReport>2026-04-01</periodOfReport>
            <issuer><issuerCik>1</issuerCik><issuerName>Example Co</issuerName></issuer>
            <reportingOwner>
                <reportingOwnerId><rptOwnerCik>2</rptOwnerCik><rptOwnerName>Owner</rptOwnerName></reportingOwnerId>
                <reportingOwnerRelationship><isDirector>1</isDirector></reportingOwnerRelationship>
            </reportingOwner>
            <nonDerivativeTable>
                <nonDerivativeTransaction>
                    <securityTitle><value>Common Stock</value></securityTitle>
                    <transactionDate><value>2026-04-01</value></transactionDate>
                    <transactionAmounts>
                        <transactionShares><value>not-a-number</value></transactionShares>
                    </transactionAmounts>
                    <ownershipNature><directOrIndirectOwnership><value>D</value></directOrIndirectOwnership></ownershipNature>
                </nonDerivativeTransaction>
            </nonDerivativeTable>
        </ownershipDocument>"#;
        assert!(matches!(
            parse(trade_xml),
            Err(ParseError::Invalid {
                field: "transactionShares",
                ..
            })
        ));
    }

    #[test]
    fn separates_derivative_and_non_derivative_rows() {
        let doc = parse(&fixture("04_planned_sale_and_option_exercise.xml")).unwrap();
        assert_eq!(doc.aff_10b5_1, Some(true));
        assert_eq!(doc.transactions.len(), 3);
        assert_eq!(
            doc.transactions.iter().filter(|t| t.is_derivative).count(),
            1
        );
        assert!(doc
            .transactions
            .iter()
            .all(|t| !t.is_open_market_purchase()));
        assert_eq!(doc.transactions[1].code, TransactionCode::S);
    }

    #[test]
    fn footnote_only_price_is_none_and_amendment_is_flagged() {
        let doc = parse(&fixture("05_late_buy_outside_window.xml")).unwrap();
        assert!(doc.is_amendment());
        assert_eq!(doc.aff_10b5_1, None);
        assert_eq!(doc.transactions[0].price_per_share, None);
        assert_eq!(doc.transactions[0].value(), None);
    }

    #[test]
    fn rejects_other_documents() {
        assert_eq!(
            parse("<html><body/></html>"),
            Err(ParseError::NotAnOwnershipDocument)
        );
        let no_issuer = "<ownershipDocument><documentType>4</documentType></ownershipDocument>";
        assert_eq!(parse(no_issuer), Err(ParseError::Missing("issuerCik")));
    }
}
