//! Forward lockbox bookkeeping for `model_method@4` (`models/method.v4.md`):
//! the freeze registration, the hash-chained prediction log's row hash and
//! feature encoding, the log deadline, and the ledger coverage check
//! (business days that are not US federal holidays).

use crate::tree::sha256_hex;
use crate::walkforward::add_days_ymd;
use std::collections::HashSet;

/// Hash that starts every model's prediction chain.
pub const CHAIN_GENESIS: &str = "0000000000000000000000000000000000000000000000000000000000000000";

/// A committed freeze registration (`models/frozen/<name>.v<N>.freeze`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FreezeRegistration {
    pub artifact_sha256: String,
    pub frozen_on: String,
    pub trained_through: String,
}

impl FreezeRegistration {
    /// Parse `key=value` lines (`artifact_sha256`, `frozen_on`, `trained_through`);
    /// `#` starts a comment. `None` when any key is missing or malformed (an
    /// unregistered placeholder).
    pub fn parse(text: &str) -> Option<Self> {
        let mut sha = None;
        let mut frozen = None;
        let mut through = None;
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (k, v) = line.split_once('=')?;
            let v = v.trim().to_string();
            match k.trim() {
                "artifact_sha256" => sha = Some(v),
                "frozen_on" => frozen = Some(v),
                "trained_through" => through = Some(v),
                _ => {}
            }
        }
        let sha = sha?;
        if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let frozen = frozen.filter(|d| is_ymd(d))?;
        let through = through.filter(|d| is_ymd(d))?;
        Some(Self {
            artifact_sha256: sha.to_ascii_lowercase(),
            frozen_on: frozen,
            trained_through: through,
        })
    }

    pub fn render(&self) -> String {
        format!(
            "# model_method@4 freeze registration: commit before the forward window starts.\nartifact_sha256={}\nfrozen_on={}\ntrained_through={}\n",
            self.artifact_sha256, self.frozen_on, self.trained_through
        )
    }

    /// Checks of `models/method.v4.md` §3.1.
    pub fn check(
        &self,
        artifact_sha256: &str,
        trained_through: &str,
        lockbox_start: &str,
    ) -> Result<(), String> {
        if !self.artifact_sha256.eq_ignore_ascii_case(artifact_sha256) {
            return Err(format!(
                "artifact SHA-256 {artifact_sha256} differs from the registered {}",
                self.artifact_sha256
            ));
        }
        if self.trained_through != trained_through {
            return Err(format!(
                "artifact trained_through {trained_through} differs from the registered {}",
                self.trained_through
            ));
        }
        if self.frozen_on.as_str() >= lockbox_start {
            return Err(format!(
                "registered freeze date {} is not before the window start {lockbox_start}",
                self.frozen_on
            ));
        }
        Ok(())
    }
}

fn is_ymd(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}

/// Features as text: shortest round-trip decimal per value, comma-joined
/// (`NaN` stays `NaN`), so a logged vector re-parses to the same bits.
pub fn encode_features(x: &[f64]) -> String {
    let parts: Vec<String> = x.iter().map(|v| format!("{v:?}")).collect();
    parts.join(",")
}

pub fn decode_features(s: &str) -> Result<Vec<f64>, String> {
    if s.is_empty() {
        return Ok(Vec::new());
    }
    s.split(',')
        .map(|p| {
            p.parse::<f64>()
                .map_err(|e| format!("bad logged feature {p:?}: {e}"))
        })
        .collect()
}

/// One prediction log row, as hashed.
#[derive(Debug, Clone, PartialEq)]
pub struct LogRow {
    pub model_id: String,
    pub seq: i64,
    pub case_ref: String,
    pub known_on: String,
    pub issuer_cik: i64,
    pub month: String,
    pub base_features: String,
    pub full_features: String,
    pub p_base: f64,
    pub p_full: f64,
    pub artifact_sha256: String,
    /// Log time as stored (UTC, `YYYY-MM-DDTHH:MM:SS.ffffffZ`).
    pub logged_at: String,
}

impl LogRow {
    /// `SHA-256(prev_hash | model_id | seq | case_ref | known_on | issuer | month |
    /// base | full | p_base | p_full | artifact | logged_at)`, probabilities as
    /// their IEEE-754 bit patterns in hex so the hash never depends on formatting.
    pub fn hash(&self, prev_hash: &str) -> String {
        let text = format!(
            "{prev_hash}|{}|{}|{}|{}|{}|{}|{}|{}|{:016x}|{:016x}|{}|{}",
            self.model_id,
            self.seq,
            self.case_ref,
            self.known_on,
            self.issuer_cik,
            self.month,
            self.base_features,
            self.full_features,
            self.p_base.to_bits(),
            self.p_full.to_bits(),
            self.artifact_sha256,
            self.logged_at
        );
        sha256_hex(text.as_bytes())
    }
}

/// Recompute a chain (rows in `seq` order, with their stored hashes); the
/// first broken row is an error.
pub fn verify_chain<'a, I>(rows: I) -> Result<(usize, String), String>
where
    I: IntoIterator<Item = (&'a LogRow, &'a str, &'a str)>,
{
    let mut prev = CHAIN_GENESIS.to_string();
    let mut n = 0usize;
    for (row, stored_prev, stored_hash) in rows {
        n += 1;
        if row.seq != n as i64 {
            return Err(format!(
                "log row {} has seq {} (gap or reorder)",
                n, row.seq
            ));
        }
        if stored_prev != prev {
            return Err(format!(
                "log row {} does not follow the previous hash",
                row.seq
            ));
        }
        let h = row.hash(&prev);
        if h != stored_hash {
            return Err(format!(
                "log row {} hash does not match its content",
                row.seq
            ));
        }
        prev = h;
    }
    Ok((n, prev))
}

/// A case counts only when logged on or before `known_on + deadline_days`
/// (`logged_on` is the US Eastern date of the log time).
pub fn logged_in_time(known_on: &str, logged_on: &str, deadline_days: i32) -> bool {
    logged_on <= add_days_ymd(known_on, deadline_days).as_str()
}

/// Days since 1970-01-01 -> weekday, Monday = 0.
fn weekday(ymd: &str) -> u32 {
    let days = day_number(ymd);
    // 1970-01-01 was a Thursday (3).
    ((days + 3).rem_euclid(7)) as u32
}

fn day_number(ymd: &str) -> i64 {
    // Differences of add_days_ymd keep this std-only and consistent.
    let y: i32 = ymd.get(..4).and_then(|s| s.parse().ok()).unwrap_or(1970);
    let m: u32 = ymd.get(5..7).and_then(|s| s.parse().ok()).unwrap_or(1);
    let d: u32 = ymd.get(8..10).and_then(|s| s.parse().ok()).unwrap_or(1);
    let yy = i64::from(y) - if m <= 2 { 1 } else { 0 };
    let era = if yy >= 0 { yy } else { yy - 399 } / 400;
    let yoe = yy - era * 400;
    let mp = (i64::from(m) + 9) % 12;
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn ymd(y: i32, m: u32, d: u32) -> String {
    format!("{y:04}-{m:02}-{d:02}")
}

/// The `n`-th (1-based) given weekday (Monday = 0) of a month.
fn nth_weekday(y: i32, m: u32, wd: u32, n: u32) -> String {
    let first = ymd(y, m, 1);
    let shift = (wd + 7 - weekday(&first)) % 7;
    add_days_ymd(&first, (shift + 7 * (n - 1)) as i32)
}

fn last_weekday(y: i32, m: u32, wd: u32) -> String {
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    let last = add_days_ymd(&ymd(ny, nm, 1), -1);
    let back = (weekday(&last) + 7 - wd) % 7;
    add_days_ymd(&last, -(back as i32))
}

/// A fixed-date holiday as observed: Saturday -> Friday, Sunday -> Monday.
fn observed(day: String) -> String {
    match weekday(&day) {
        5 => add_days_ymd(&day, -1),
        6 => add_days_ymd(&day, 1),
        _ => day,
    }
}

/// US federal holidays (observed) of a year: the days the SEC is closed by law.
pub fn us_federal_holidays(year: i32) -> Vec<String> {
    let mut v = vec![
        observed(ymd(year, 1, 1)),
        nth_weekday(year, 1, 0, 3),
        nth_weekday(year, 2, 0, 3),
        last_weekday(year, 5, 0),
        observed(ymd(year, 7, 4)),
        nth_weekday(year, 9, 0, 1),
        nth_weekday(year, 10, 0, 2),
        observed(ymd(year, 11, 11)),
        nth_weekday(year, 11, 3, 4),
        observed(ymd(year, 12, 25)),
    ];
    if year >= 2021 {
        v.push(observed(ymd(year, 6, 19)));
    }
    // New Year of the next year observed on 12-31 of this one.
    let next_ny = observed(ymd(year + 1, 1, 1));
    if next_ny.starts_with(&format!("{year:04}")) {
        v.push(next_ny);
    }
    v.retain(|d| d.starts_with(&format!("{year:04}")));
    v.sort();
    v
}

/// Business days in `[from, to]` (weekdays, not federal holidays) missing from `have`.
pub fn missing_business_days(from: &str, to: &str, have: &HashSet<String>) -> Vec<String> {
    if !is_ymd(from) || !is_ymd(to) || from > to {
        return Vec::new();
    }
    let mut holidays: HashSet<String> = HashSet::new();
    let y0: i32 = from.get(..4).and_then(|s| s.parse().ok()).unwrap_or(1970);
    let y1: i32 = to.get(..4).and_then(|s| s.parse().ok()).unwrap_or(y0);
    for y in y0..=y1 {
        holidays.extend(us_federal_holidays(y));
    }
    let mut out = Vec::new();
    let mut d = from.to_string();
    while d.as_str() <= to {
        if weekday(&d) < 5 && !holidays.contains(&d) && !have.contains(&d) {
            out.push(d.clone());
        }
        d = add_days_ymd(&d, 1);
    }
    out
}

/// `models/method.v4.md` §3.4 coverage rule: both shares at least 0.90.
pub fn log_coverage_ok(in_both: usize, extracted: usize, logged_in_time: usize) -> bool {
    extracted > 0
        && logged_in_time > 0
        && in_both * 10 >= extracted * 9
        && in_both * 10 >= logged_in_time * 9
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holidays_match_the_federal_calendar() {
        assert_eq!(
            us_federal_holidays(2027),
            vec![
                "2027-01-01",
                "2027-01-18",
                "2027-02-15",
                "2027-05-31",
                "2027-06-18",
                "2027-07-05",
                "2027-09-06",
                "2027-10-11",
                "2027-11-11",
                "2027-11-25",
                "2027-12-24",
                "2027-12-31",
            ]
        );
        let h26 = us_federal_holidays(2026);
        assert!(h26.contains(&"2026-11-26".to_string()));
        assert!(h26.contains(&"2026-07-03".to_string()));
        assert!(h26.contains(&"2026-12-25".to_string()));
    }

    #[test]
    fn missing_days_skip_weekends_and_holidays() {
        let mut have = HashSet::new();
        for d in ["2027-01-04", "2027-01-05", "2027-01-07"] {
            have.insert(d.to_string());
        }
        // 2027-01-01 Fri holiday, 01-02/03 weekend, 01-06 missing, 01-08 missing.
        assert_eq!(
            missing_business_days("2027-01-01", "2027-01-08", &have),
            vec!["2027-01-06", "2027-01-08"]
        );
    }

    #[test]
    fn features_round_trip_bit_for_bit() {
        let x = vec![0.1, -0.0, 1e-300, f64::NAN, 123456.789, 2.0f64.ln_1p()];
        let back = decode_features(&encode_features(&x)).unwrap();
        for (a, b) in x.iter().zip(&back) {
            assert!(a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan()));
        }
        assert!(decode_features("").unwrap().is_empty());
    }

    fn row(seq: i64) -> LogRow {
        LogRow {
            model_id: "m@1".into(),
            seq,
            case_ref: format!("c{seq}"),
            known_on: "2027-01-04".into(),
            issuer_cik: 42,
            month: "2027-01".into(),
            base_features: "1.0,2.0".into(),
            full_features: "1.0,2.0,3.0".into(),
            p_base: 0.25,
            p_full: 0.5,
            artifact_sha256: "ab".repeat(32),
            logged_at: "2027-01-05T01:02:03.000000Z".into(),
        }
    }

    #[test]
    fn chain_detects_edits_and_gaps() {
        let rows = [row(1), row(2), row(3)];
        let mut prevs = Vec::new();
        let mut hashes = Vec::new();
        let mut prev = CHAIN_GENESIS.to_string();
        for r in &rows {
            prevs.push(prev.clone());
            let h = r.hash(&prev);
            hashes.push(h.clone());
            prev = h;
        }
        let ok = verify_chain(
            rows.iter()
                .zip(prevs.iter().zip(hashes.iter()))
                .map(|(r, (p, h))| (r, p.as_str(), h.as_str())),
        )
        .unwrap();
        assert_eq!(ok, (3, prev.clone()));

        let mut edited = rows.clone();
        edited[1].p_full = 0.51;
        assert!(verify_chain(
            edited
                .iter()
                .zip(prevs.iter().zip(hashes.iter()))
                .map(|(r, (p, h))| (r, p.as_str(), h.as_str())),
        )
        .is_err());

        let gap = [rows[0].clone(), rows[2].clone()];
        let gp = [prevs[0].clone(), prevs[2].clone()];
        let gh = [hashes[0].clone(), hashes[2].clone()];
        assert!(
            verify_chain(gap.iter().zip(gp.iter().zip(gh.iter())).map(|(r, (p, h))| (
                r,
                p.as_str(),
                h.as_str()
            )),)
            .is_err()
        );
    }

    #[test]
    fn registration_parses_and_checks() {
        assert!(FreezeRegistration::parse("unregistered\n").is_none());
        let r = FreezeRegistration {
            artifact_sha256: "a".repeat(64),
            frozen_on: "2026-12-13".into(),
            trained_through: "2026-10-30".into(),
        };
        let back = FreezeRegistration::parse(&r.render()).unwrap();
        assert_eq!(back, r);
        assert!(back
            .check(&"a".repeat(64), "2026-10-30", "2027-01-01")
            .is_ok());
        assert!(back
            .check(&"b".repeat(64), "2026-10-30", "2027-01-01")
            .is_err());
        assert!(back
            .check(&"a".repeat(64), "2026-10-31", "2027-01-01")
            .is_err());
        assert!(back
            .check(&"a".repeat(64), "2026-10-30", "2026-12-13")
            .is_err());
    }

    #[test]
    fn deadline_and_coverage_rules() {
        assert!(logged_in_time("2027-01-04", "2027-01-18", 14));
        assert!(!logged_in_time("2027-01-04", "2027-01-19", 14));
        assert!(log_coverage_ok(90, 100, 95));
        assert!(!log_coverage_ok(89, 100, 95));
        assert!(!log_coverage_ok(90, 95, 101));
        assert!(!log_coverage_ok(0, 0, 0));
    }

    #[test]
    fn missing_business_days_rejects_malformed_dates_without_looping() {
        let empty = HashSet::new();
        assert!(missing_business_days("bad-date", "2027-01-10", &empty).is_empty());
        assert!(missing_business_days("2027-01-10", "2027-01-01", &empty).is_empty());
    }
}
