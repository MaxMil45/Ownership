//! Turns a downloaded filing (its XML plus the `.meta.txt` sidecar) into the
//! rows of the `filing` and `insider_transaction` tables. No database here:
//! everything in this module is plain data and is tested offline.
//!
//! Decisions the schema forces, and how they are made:
//!
//! * `filing.filer_cik` is the **first reporting owner** (the person or entity
//!   that filed). The issuer's CIK is on each transaction row.
//! * `insider_transaction.owner_cik` holds one owner (the first). Every owner
//!   of a joint filing, in document order, goes to `filing_owner`.
//! * `accepted_at` needs a real time. If a sidecar has none, the filing is
//!   rejected rather than given an invented time.
//! * **Amendment rows wait for their link.** The rows of a `3/A`, `4/A` or
//!   `5/A` go to `amendment_transaction`, not to the ledger. They enter
//!   `insider_transaction` only when the loader has found the one report the
//!   amendment amends and the amendment restates it (see [`crate::amend`] and
//!   ADR 0005).

use oe_core::sha256_hex;
use oe_core::{AcquiredDisposed, OwnershipDocument, OwnershipNature};

/// The fields of a `.meta.txt` sidecar that the loader uses.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sidecar {
    pub accession: Option<String>,
    pub form: Option<String>,
    /// UTC timestamp written by `oe recent-form4`, e.g. `2026-10-05T22:42:45.000Z`.
    pub accepted_utc: Option<String>,
    /// US Eastern timestamp written by `oe daily-form4` / `oe follow`,
    /// e.g. `2026-10-05T18:42:45`.
    pub accepted_eastern: Option<String>,
    pub url: Option<String>,
    /// SHA-256 of the full document as downloaded, when the file beside the
    /// sidecar is an excerpt of it (10-Q/10-K reports, ADR 0009). The ledger's
    /// fingerprint is then the original's, so the receipt still names the
    /// SEC's file. Only a 64-character lowercase hex value is kept.
    pub original_sha256: Option<String>,
}

impl Sidecar {
    pub fn parse(text: &str) -> Sidecar {
        let mut s = Sidecar::default();
        for (key, value) in oe_core::text::key_values(text) {
            let owned = Some(value.to_string());
            match key {
                "accession" => s.accession = owned,
                "form" => s.form = owned,
                "accepted" => s.accepted_utc = owned,
                "accepted_eastern" => s.accepted_eastern = owned,
                "url" => s.url = owned,
                "original_sha256"
                    if value.len() == 64
                        && value
                            .bytes()
                            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) =>
                {
                    s.original_sha256 = owned
                }
                _ => {}
            }
        }
        s
    }

    /// The acceptance time as text PostgreSQL reads as a `timestamptz` with an
    /// explicit zone, so the server (not this code) applies daylight saving.
    pub fn accepted_at(&self) -> Option<String> {
        if let Some(utc) = &self.accepted_utc {
            let (date, rest) = utc.split_once('T')?;
            let time = rest.strip_suffix('Z')?;
            let time = time.split('.').next()?;
            return valid_clock(time).then(|| format!("{date} {time}+00"));
        }
        let (date, time) = self.accepted_eastern.as_deref()?.split_once('T')?;
        valid_clock(time).then(|| format!("{date} {time} America/New_York"))
    }
}

/// `HH:MM:SS` with plausible values.
fn valid_clock(t: &str) -> bool {
    let p: Vec<&str> = t.split(':').collect();
    p.len() == 3
        && p.iter()
            .all(|x| x.len() == 2 && x.bytes().all(|b| b.is_ascii_digit()))
        && p[0] < "24"
        && p[1] < "60"
        && p[2] < "61"
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilingRow {
    pub accession: String,
    pub form_type: String,
    pub filer_cik: u64,
    /// Text for a `timestamptz` column, see [`Sidecar::accepted_at`].
    pub accepted_at: String,
    pub source_url: String,
    pub raw_sha256: String,
    /// `xml` (parsed from the filing) or `bulk` (a quarterly data set).
    pub source: &'static str,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TransactionRow {
    pub accession: String,
    /// Position among the document's transaction rows, starting at 0.
    pub row_in_filing: i32,
    pub issuer_cik: u64,
    pub owner_cik: u64,
    pub is_derivative: bool,
    pub transaction_date: String,
    pub code: String,
    pub shares: Option<f64>,
    pub price_per_share: Option<f64>,
    pub acquired_disposed: Option<char>,
    pub shares_after: Option<f64>,
    pub direct_indirect: Option<char>,
    pub plan_10b5_1: Option<bool>,
}

/// Security title and indirect-ownership explanation for one transaction row
/// (table `insider_transaction_detail`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransactionDetailRow {
    pub accession: String,
    pub row_in_filing: i32,
    pub security_title: String,
    pub nature_of_ownership: Option<String>,
}

/// One holding-only row (`nonDerivativeHolding` / `derivativeHolding`), stored
/// in `ownership_holding`. Its date is the filing's `period_of_report`.
#[derive(Debug, Clone, PartialEq)]
pub struct HoldingRow {
    pub accession: String,
    /// Position among the document's holding rows, starting at 0.
    pub row_in_filing: i32,
    pub issuer_cik: u64,
    pub owner_cik: u64,
    pub is_derivative: bool,
    pub period_of_report: Option<String>,
    pub security_title: String,
    pub shares: Option<f64>,
    pub direct_indirect: Option<char>,
    pub nature_of_ownership: Option<String>,
}

/// One reporting owner's name and relationship to the issuer, as filed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnerRole {
    pub name: String,
    pub is_director: bool,
    pub is_officer: bool,
    pub is_ten_percent_owner: bool,
    pub is_other: bool,
    pub officer_title: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Prepared {
    pub filing: FilingRow,
    pub issuer_cik: u64,
    /// Every reporting owner's CIK, in document order; the first is `filing.filer_cik`.
    pub owners: Vec<u64>,
    /// Amendments only: `dateOfOriginalSubmission`, `YYYY-MM-DD`.
    pub date_of_original_submission: Option<String>,
    /// `periodOfReport`, `YYYY-MM-DD` (date of holding-only rows).
    pub period_of_report: Option<String>,
    /// Every reporting owner as named in the filing, in the order of `owners`
    /// (table `filing_owner_role`).
    pub owner_roles: Vec<OwnerRole>,
    /// The issuer's name and trading symbol as the filing gives them
    /// (table `ownership_issuer`).
    pub issuer_name: String,
    pub ticker: Option<String>,
    /// All transaction rows. For an amendment they go to
    /// `amendment_transaction` (see module docs).
    pub transactions: Vec<TransactionRow>,
    /// Security title and nature of ownership for every transaction row
    /// (table `insider_transaction_detail`).
    pub transaction_details: Vec<TransactionDetailRow>,
    /// Holding-only rows (`nonDerivativeHolding` / `derivativeHolding`,
    /// table `ownership_holding`).
    pub holdings: Vec<HoldingRow>,
}

impl Prepared {
    pub fn is_amendment(&self) -> bool {
        self.filing.form_type.ends_with("/A")
    }

    /// Rows that go straight into the ledger (none for an amendment).
    pub fn ledger_rows(&self) -> &[TransactionRow] {
        if self.is_amendment() {
            &[]
        } else {
            &self.transactions
        }
    }

    /// Rows that wait in `amendment_transaction` for the amendment's link.
    pub fn amendment_rows(&self) -> &[TransactionRow] {
        if self.is_amendment() {
            &self.transactions
        } else {
            &[]
        }
    }

    /// `filing_owner` COPY lines: accession, position, owner CIK.
    pub fn owner_copy_lines(&self) -> String {
        self.owners
            .iter()
            .enumerate()
            .map(|(i, cik)| format!("{}\t{i}\t{cik}\n", copy_field(&self.filing.accession)))
            .collect()
    }

    /// `filing_owner_role` COPY lines, one per owner.
    pub fn owner_role_copy_lines(&self) -> String {
        let b = |v: bool| if v { "t" } else { "f" };
        self.owners
            .iter()
            .zip(&self.owner_roles)
            .enumerate()
            .map(|(i, (cik, r))| {
                format!(
                    "{}	{i}	{cik}	{}	{}	{}	{}	{}	{}
",
                    copy_field(&self.filing.accession),
                    copy_field(&r.name),
                    b(r.is_director),
                    b(r.is_officer),
                    b(r.is_ten_percent_owner),
                    b(r.is_other),
                    opt_field(r.officer_title.as_deref()),
                )
            })
            .collect()
    }

    /// The `ownership_issuer` COPY line.
    pub fn issuer_copy_line(&self) -> String {
        format!(
            "{}	{}	{}	{}
",
            copy_field(&self.filing.accession),
            self.issuer_cik,
            copy_field(&self.issuer_name),
            opt_field(self.ticker.as_deref())
        )
    }

    /// The `ownership_filing` COPY line.
    pub fn ownership_copy_line(&self) -> String {
        format!(
            "{}\t{}\t{}\n",
            copy_field(&self.filing.accession),
            self.issuer_cik,
            opt_field(self.date_of_original_submission.as_deref())
        )
    }

    /// The `ownership_filing_detail` COPY line.
    pub fn filing_detail_copy_line(&self) -> String {
        format!(
            "{}\t{}\n",
            copy_field(&self.filing.accession),
            opt_field(self.period_of_report.as_deref())
        )
    }

    /// `insider_transaction_detail` COPY lines.
    pub fn transaction_detail_copy_lines(&self) -> String {
        self.transaction_details
            .iter()
            .map(|d| {
                format!(
                    "{}\t{}\t{}\t{}\n",
                    copy_field(&d.accession),
                    d.row_in_filing,
                    copy_field(&d.security_title),
                    opt_field(d.nature_of_ownership.as_deref())
                )
            })
            .collect()
    }

    /// `ownership_holding` COPY lines.
    pub fn holding_copy_lines(&self) -> String {
        self.holdings
            .iter()
            .map(|h| {
                format!(
                    "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                    copy_field(&h.accession),
                    h.row_in_filing,
                    h.issuer_cik,
                    h.owner_cik,
                    if h.is_derivative { "t" } else { "f" },
                    opt_field(h.period_of_report.as_deref()),
                    copy_field(&h.security_title),
                    opt_field(h.shares),
                    opt_field(h.direct_indirect),
                    opt_field(h.nature_of_ownership.as_deref())
                )
            })
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrepareError {
    Parse(String),
    NoAccession,
    /// The sidecar has no usable acceptance time.
    NoAcceptanceTime,
    /// The sidecar says one form, the XML another.
    FormMismatch {
        sidecar: String,
        xml: String,
    },
}

impl std::fmt::Display for PrepareError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PrepareError::Parse(e) => write!(f, "the parser rejected the XML: {e}"),
            PrepareError::NoAccession => f.write_str("the sidecar has no accession number"),
            PrepareError::NoAcceptanceTime => f.write_str(
                "the sidecar has no readable acceptance time (accepted / accepted_eastern)",
            ),
            PrepareError::FormMismatch { sidecar, xml } => {
                write!(f, "sidecar says form {sidecar:?} but the XML says {xml:?}")
            }
        }
    }
}

impl std::error::Error for PrepareError {}

/// Builds the rows for one filing. `xml` is hashed exactly as given.
pub fn prepare(xml: &str, sidecar: &Sidecar) -> Result<Prepared, PrepareError> {
    let doc = oe_form4::parse(xml).map_err(|e| PrepareError::Parse(e.to_string()))?;
    let accession = sidecar.accession.clone().ok_or(PrepareError::NoAccession)?;
    let accepted_at = sidecar
        .accepted_at()
        .ok_or(PrepareError::NoAcceptanceTime)?;
    if let Some(form) = &sidecar.form {
        if *form != doc.document_type {
            return Err(PrepareError::FormMismatch {
                sidecar: form.clone(),
                xml: doc.document_type,
            });
        }
    }
    let source_url = sidecar.url.clone().unwrap_or_else(|| {
        format!(
            "https://www.sec.gov/Archives/edgar/data/{}/{}.txt",
            doc.issuer.cik.0, accession
        )
    });
    prepare_document(
        &doc,
        &accession,
        accepted_at,
        source_url,
        sha256_hex(xml.as_bytes()),
        "xml",
    )
}

/// Builds the rows for one filing from the SEC's quarterly data set
/// (ADR 0008). `zip_url` is the quarter's archive; the filing's
/// `source_url` is that URL with `#<accession>`. The data set has only the
/// filing date, so `accepted_at` is 23:59:59 US Eastern on it: never earlier
/// than the real acceptance. The fingerprint is of the fields loaded.
pub fn prepare_bulk(f: &oe_bulk::BulkFiling, zip_url: &str) -> Result<Prepared, PrepareError> {
    prepare_document(
        &f.document,
        &f.accession,
        format!("{} 23:59:59 America/New_York", f.filing_date),
        format!("{zip_url}#{}", f.accession),
        sha256_hex(oe_bulk::canonical_text(f).as_bytes()),
        "bulk",
    )
}

fn prepare_document(
    doc: &OwnershipDocument,
    accession: &str,
    accepted_at: String,
    source_url: String,
    raw_sha256: String,
    source: &'static str,
) -> Result<Prepared, PrepareError> {
    let Some(owner) = doc.owners.first() else {
        return Err(PrepareError::Parse("no reporting owner".into()));
    };
    let filing = FilingRow {
        accession: accession.to_string(),
        form_type: doc.document_type.clone(),
        filer_cik: owner.cik.0,
        accepted_at,
        source_url,
        raw_sha256,
        source,
    };
    Ok(Prepared {
        filing,
        issuer_cik: doc.issuer.cik.0,
        owners: doc.owners.iter().map(|o| o.cik.0).collect(),
        owner_roles: doc
            .owners
            .iter()
            .map(|o| OwnerRole {
                name: o.name.trim().to_string(),
                is_director: o.relationship.is_director,
                is_officer: o.relationship.is_officer,
                is_ten_percent_owner: o.relationship.is_ten_percent_owner,
                is_other: o.relationship.is_other,
                officer_title: o
                    .relationship
                    .officer_title
                    .as_deref()
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .map(str::to_string),
            })
            .collect(),
        issuer_name: doc.issuer.name.trim().to_string(),
        ticker: doc
            .issuer
            .ticker
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty() && !t.eq_ignore_ascii_case("none"))
            .map(str::to_string),
        date_of_original_submission: doc.date_of_original_submission.map(|d| d.to_string()),
        period_of_report: doc.period_of_report.map(|d| d.to_string()),
        transactions: transaction_rows(doc, accession),
        transaction_details: transaction_detail_rows(doc, accession),
        holdings: holding_rows(doc, accession),
    })
}

fn transaction_detail_rows(doc: &OwnershipDocument, accession: &str) -> Vec<TransactionDetailRow> {
    doc.transactions
        .iter()
        .enumerate()
        .map(|(i, t)| TransactionDetailRow {
            accession: accession.to_string(),
            row_in_filing: i as i32,
            security_title: t.security_title.trim().to_string(),
            nature_of_ownership: t
                .nature_of_ownership
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
        })
        .collect()
}

fn holding_rows(doc: &OwnershipDocument, accession: &str) -> Vec<HoldingRow> {
    let owner = doc.owners[0].cik.0;
    let period = doc.period_of_report.map(|d| d.to_string());
    doc.holdings
        .iter()
        .enumerate()
        .map(|(i, h)| HoldingRow {
            accession: accession.to_string(),
            row_in_filing: i as i32,
            issuer_cik: doc.issuer.cik.0,
            owner_cik: owner,
            is_derivative: h.is_derivative,
            period_of_report: period.clone(),
            security_title: h.security_title.trim().to_string(),
            shares: h.shares,
            direct_indirect: h.ownership.map(|o| match o {
                OwnershipNature::Direct => 'D',
                OwnershipNature::Indirect => 'I',
            }),
            nature_of_ownership: h
                .nature_of_ownership
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
        })
        .collect()
}

fn transaction_rows(doc: &OwnershipDocument, accession: &str) -> Vec<TransactionRow> {
    let owner = doc.owners[0].cik.0;
    doc.transactions
        .iter()
        .enumerate()
        .map(|(i, t)| TransactionRow {
            accession: accession.to_string(),
            row_in_filing: i as i32,
            issuer_cik: doc.issuer.cik.0,
            owner_cik: owner,
            is_derivative: t.is_derivative,
            transaction_date: t.date.to_string(),
            code: t.code.as_str().to_string(),
            shares: t.shares,
            price_per_share: t.price_per_share,
            acquired_disposed: t.acquired_disposed.map(|a| match a {
                AcquiredDisposed::Acquired => 'A',
                AcquiredDisposed::Disposed => 'D',
            }),
            shares_after: t.shares_owned_after,
            direct_indirect: t.ownership.map(|o| match o {
                OwnershipNature::Direct => 'D',
                OwnershipNature::Indirect => 'I',
            }),
            plan_10b5_1: doc.aff_10b5_1,
        })
        .collect()
}

// ---------------------------------------------------------------------------
// COPY text format (the staging step of the load)

/// Escapes one value for PostgreSQL's `COPY ... FROM STDIN` text format.
pub fn copy_field(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c => out.push(c),
        }
    }
    out
}

fn opt_field<T: ToString>(v: Option<T>) -> String {
    v.map_or_else(|| "\\N".to_string(), |x| copy_field(&x.to_string()))
}

/// Formats an optional string for PostgreSQL `COPY ... FROM STDIN` text format.
pub(crate) fn copy_opt(v: Option<&str>) -> String {
    v.map_or_else(|| "\\N".to_string(), copy_field)
}

/// Formats an optional numeric or Display value for PostgreSQL `COPY` text format.
pub(crate) fn copy_opt_num<T: ToString>(v: Option<T>) -> String {
    v.map_or_else(|| "\\N".to_string(), |x| x.to_string())
}

/// Escapes `%`, `_` and `\` for a PostgreSQL `ILIKE` / `LIKE` pattern.
pub(crate) fn escape_like(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

/// Converts a `YYYY-MM-DD` (or `YYYY-MM`) period string into a linear month index.
pub(crate) fn period_months(period: &str) -> i32 {
    let y: i32 = period.get(..4).and_then(|v| v.parse().ok()).unwrap_or(0);
    let m: i32 = period.get(5..7).and_then(|v| v.parse().ok()).unwrap_or(1);
    y * 12 + m
}

impl FilingRow {
    pub fn copy_line(&self) -> String {
        format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            copy_field(&self.accession),
            copy_field(&self.form_type),
            self.filer_cik,
            copy_field(&self.accepted_at),
            copy_field(&self.source_url),
            self.raw_sha256,
            self.source
        )
    }
}

impl TransactionRow {
    pub fn copy_line(&self) -> String {
        // Rust prints an f64 in plain decimal (never 1e6), which PostgreSQL's
        // numeric accepts as text.
        format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            copy_field(&self.accession),
            self.row_in_filing,
            self.issuer_cik,
            self.owner_cik,
            if self.is_derivative { "t" } else { "f" },
            self.transaction_date,
            copy_field(&self.code),
            opt_field(self.shares),
            opt_field(self.price_per_share),
            opt_field(self.acquired_disposed),
            opt_field(self.shares_after),
            opt_field(self.direct_indirect),
            opt_field(self.plan_10b5_1.map(|b| if b { "t" } else { "f" })),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn real(name: &str) -> (String, Sidecar) {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/form4/real");
        let xml = std::fs::read_to_string(dir.join(format!("{name}.xml"))).unwrap();
        let meta = std::fs::read_to_string(dir.join(format!("{name}.meta.txt"))).unwrap();
        (xml, Sidecar::parse(&meta))
    }

    #[test]
    fn sidecar_timestamps_become_zoned_text() {
        let utc = Sidecar::parse("accession=a\naccepted=2026-10-05T22:42:45.000Z\n");
        assert_eq!(utc.accepted_at().as_deref(), Some("2026-10-05 22:42:45+00"));
        let east = Sidecar::parse("accession=a\naccepted_eastern=2026-10-05T18:42:45\n");
        assert_eq!(
            east.accepted_at().as_deref(),
            Some("2026-10-05 18:42:45 America/New_York")
        );
        // UTC wins when both are present.
        let both = Sidecar::parse(
            "accepted=2026-10-05T22:42:45.000Z\naccepted_eastern=2026-10-05T18:42:45\n",
        );
        assert_eq!(
            both.accepted_at().as_deref(),
            Some("2026-10-05 22:42:45+00")
        );
        for bad in [
            "",
            "accepted=garbage",
            "accepted=2026-10-05T25:00:00.000Z",
            "accepted_eastern=2026-10-05",
        ] {
            assert_eq!(Sidecar::parse(bad).accepted_at(), None, "{bad:?}");
        }
    }

    #[test]
    fn a_plain_form4_becomes_one_filing_and_its_rows() {
        let (xml, side) = real("aapl_0001140361-26-044773");
        let p = prepare(&xml, &side).unwrap();
        assert_eq!(p.filing.accession, "0001140361-26-044773");
        assert_eq!(p.filing.form_type, "4");
        assert_eq!(p.filing.raw_sha256, sha256_hex(xml.as_bytes()));
        assert_eq!(p.transactions.len(), 3);
        assert_eq!(p.ledger_rows().len(), 3);
        assert!(p.amendment_rows().is_empty() && !p.is_amendment());
        assert_eq!(p.issuer_cik, 320193);
        assert_eq!(p.date_of_original_submission, None);
        let rows: Vec<i32> = p.transactions.iter().map(|t| t.row_in_filing).collect();
        assert_eq!(rows, [0, 1, 2]);
        assert!(p.transactions.iter().all(|t| t.issuer_cik == 320193));
        assert!(p.transactions.iter().all(|t| t.plan_10b5_1 == Some(false)));
        let codes: Vec<&str> = p.transactions.iter().map(|t| t.code.as_str()).collect();
        assert!(codes.contains(&"G") && codes.contains(&"S"));
    }

    #[test]
    fn raw_hash_matches_an_independent_sha256_of_the_real_file() {
        // Expected value from PowerShell: (Get-FileHash <file> -Algorithm SHA256).
        let (xml, side) = real("msft_0000789019-26-000213");
        assert_eq!(
            prepare(&xml, &side).unwrap().filing.raw_sha256,
            "5c4bfce50b225532473dff3885188f2ab22e54180dbde07a7238e07289b7655e"
        );
    }

    #[test]
    fn amendment_rows_wait_for_their_link() {
        let (xml, side) = real("nvda_0002152188-26-000007");
        let p = prepare(&xml, &side).unwrap();
        assert_eq!(p.filing.form_type, "4/A");
        assert!(p.is_amendment());
        assert!(p.ledger_rows().is_empty());
        assert_eq!(p.amendment_rows().len(), 1);
        assert_eq!(p.date_of_original_submission.as_deref(), Some("2026-09-11"));
        assert_eq!(
            p.ownership_copy_line(),
            "0002152188-26-000007\t1045810\t2026-09-11\n"
        );
    }

    #[test]
    fn joint_filing_uses_the_first_owner_as_filer() {
        let (xml, side) = real("brk_0001193125-26-445930");
        let p = prepare(&xml, &side).unwrap();
        assert_eq!(p.filing.filer_cik, 1_067_983); // Berkshire Hathaway, listed first
        assert_eq!(p.transactions.len(), 3);
        assert!(p.transactions.iter().all(|t| t.owner_cik == 1_067_983));
        // Both owners are kept, in document order (Warren Buffett second).
        assert_eq!(p.owners, [1_067_983, 315_090]);
        assert_eq!(
            p.owner_copy_lines(),
            "0001193125-26-445930\t0\t1067983\n0001193125-26-445930\t1\t315090\n"
        );
        assert_eq!(
            p.ownership_copy_line(),
            "0001193125-26-445930\t908937\t\\N\n"
        );
    }

    #[test]
    fn form3_is_a_filing_without_transaction_rows_but_keeps_holdings() {
        let (xml, side) = real("oxy_0001628280-26-071244");
        let p = prepare(&xml, &side).unwrap();
        assert_eq!(p.filing.form_type, "3");
        assert!(p.transactions.is_empty() && !p.is_amendment());
        assert_eq!(p.period_of_report.as_deref(), Some("2026-10-26"));
        assert!(!p.holdings.is_empty());
        assert_eq!(p.holdings[0].shares, Some(179935.0));
        assert_eq!(p.holdings[0].direct_indirect, Some('D'));
        assert_eq!(p.holdings[1].shares, Some(7724.0));
        assert_eq!(p.holdings[1].direct_indirect, Some('I'));
        assert_eq!(
            p.holdings[1].nature_of_ownership.as_deref(),
            Some("By OPC Savings Plan")
        );
    }

    #[test]
    fn every_real_fixture_prepares_and_row_counts_match_the_manifest() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/form4/real");
        let manifest = std::fs::read_to_string(dir.join("MANIFEST.tsv")).unwrap();
        let (mut loaded, mut held) = (0usize, 0usize);
        for line in manifest.lines().skip(1) {
            let c: Vec<&str> = line.split('\t').collect();
            let rows: usize = c[3].parse::<usize>().unwrap() + c[4].parse::<usize>().unwrap();
            let (xml, side) = real(c[0].trim_end_matches(".xml"));
            let p = prepare(&xml, &side).unwrap_or_else(|e| panic!("{}: {e}", c[0]));
            assert_eq!(p.transactions.len(), rows, "{}", c[0]);
            assert_eq!(p.owners.len(), c[2].parse::<usize>().unwrap(), "{}", c[0]);
            if c[1].ends_with("/A") {
                assert_eq!(
                    (p.ledger_rows().len(), p.amendment_rows().len()),
                    (0, rows),
                    "{}",
                    c[0]
                );
                held += rows;
            } else {
                assert_eq!(p.ledger_rows().len(), rows, "{}", c[0]);
                loaded += rows;
            }
        }
        // 85 transaction rows in the 25 fixtures (see `oe cluster-buys`), of which
        // the amendments hold 1 + 2 + 3 + 2 + 2 + ... counted from the manifest.
        assert_eq!(loaded + held, 85);
        assert!(held > 0 && loaded > held);
    }

    #[test]
    fn rejects_bad_sidecars() {
        let (xml, side) = real("msft_0000789019-26-000213");
        let no_time = Sidecar {
            accepted_utc: None,
            accepted_eastern: None,
            ..side.clone()
        };
        assert_eq!(prepare(&xml, &no_time), Err(PrepareError::NoAcceptanceTime));
        let no_acc = Sidecar {
            accession: None,
            ..side.clone()
        };
        assert_eq!(prepare(&xml, &no_acc), Err(PrepareError::NoAccession));
        let wrong = Sidecar {
            form: Some("5".into()),
            ..side
        };
        assert!(matches!(
            prepare(&xml, &wrong),
            Err(PrepareError::FormMismatch { .. })
        ));
        assert!(matches!(
            prepare("<html/>", &Sidecar::default()),
            Err(PrepareError::Parse(_))
        ));
    }

    #[test]
    fn copy_text_escapes_and_marks_nulls() {
        assert_eq!(copy_field("a\tb\\c\nd\re"), "a\\tb\\\\c\\nd\\re");
        let row = TransactionRow {
            accession: "0000000000-26-000001".into(),
            row_in_filing: 2,
            issuer_cik: 5,
            owner_cik: 6,
            is_derivative: true,
            transaction_date: "2026-03-02".into(),
            code: "S".into(),
            shares: Some(10000.0),
            price_per_share: Some(12.8125),
            acquired_disposed: Some('D'),
            shares_after: None,
            direct_indirect: Some('I'),
            plan_10b5_1: None,
        };
        assert_eq!(
            row.copy_line(),
            "0000000000-26-000001\t2\t5\t6\tt\t2026-03-02\tS\t10000\t12.8125\tD\t\\N\tI\t\\N\n"
        );
        // Large values stay plain decimals, never exponent notation.
        assert_eq!(opt_field(Some(96_000_000.0_f64)), "96000000");
        assert_eq!(opt_field(Some(0.0000001_f64)), "0.0000001");
    }

    #[test]
    fn filing_copy_line_has_seven_tab_separated_fields() {
        let (xml, side) = real("msft_0000789019-26-000213");
        let line = prepare(&xml, &side).unwrap().filing.copy_line();
        assert_eq!(line.matches('\t').count(), 6);
        assert!(line.ends_with("\txml\n"));
    }

    #[test]
    fn a_bulk_filing_prepares_like_its_xml() {
        // The same filing as the msft fixture, as the quarterly data set
        // would give it: parsed document, filing date only.
        let (xml, side) = real("msft_0000789019-26-000213");
        let from_xml = prepare(&xml, &side).unwrap();
        let bulk = oe_bulk::BulkFiling {
            accession: from_xml.filing.accession.clone(),
            filing_date: "2026-10-05".parse().unwrap(),
            document: oe_form4::parse(&xml).unwrap(),
        };
        let p = prepare_bulk(&bulk, "https://www.sec.gov/files/x/2026q4_form345.zip").unwrap();
        assert_eq!(p.filing.source, "bulk");
        assert_eq!(p.filing.accepted_at, "2026-10-05 23:59:59 America/New_York");
        assert_eq!(
            p.filing.source_url,
            format!(
                "https://www.sec.gov/files/x/2026q4_form345.zip#{}",
                p.filing.accession
            )
        );
        assert_eq!(p.filing.raw_sha256.len(), 64);
        assert_ne!(p.filing.raw_sha256, from_xml.filing.raw_sha256);
        assert_eq!(p.transactions, from_xml.transactions);
        assert_eq!(p.transaction_details, from_xml.transaction_details);
        assert_eq!(p.holdings, from_xml.holdings);
        assert_eq!(p.owners, from_xml.owners);
        assert!(p.filing.copy_line().ends_with("\tbulk\n"));
    }
}
