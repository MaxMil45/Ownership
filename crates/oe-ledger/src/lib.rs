//! Append-only, point-in-time ledger.
//!
//! Every fact carries two dates:
//!
//! * `valid_on`: when the fact was true in the world (a transaction date, a
//!   quarter end);
//! * `known_on`: when the public could first know it (the SEC acceptance date).
//!
//! Amendments are appended, never written over. Queries ask "what did we
//! know about this key as of date X?", which is what makes backtests honest.
//!
//! This in-memory version defines the semantics and the tests. The PostgreSQL
//! schema in `migrations/0001_init.sql` implements the same rules for the
//! live system.

use oe_core::Date;

/// Index of a fact in the ledger. Stable: facts are never removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FactId(pub usize);

#[derive(Debug, Clone, PartialEq)]
pub struct Fact<T> {
    pub key: String,
    pub value: T,
    pub valid_on: Date,
    pub known_on: Date,
    /// Where the fact came from, for example an accession number.
    pub source: String,
    /// The earlier fact this one corrects, if it is an amendment.
    pub supersedes: Option<FactId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LedgerError {
    /// An amendment pointed at a fact that does not exist.
    UnknownFact(FactId),
    /// An amendment pointed at a fact with a different key.
    KeyMismatch { expected: String, found: String },
    /// An amendment claimed to be known before the fact it corrects.
    KnownBeforeOriginal,
}

impl std::fmt::Display for LedgerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LedgerError::UnknownFact(id) => write!(f, "unknown fact {}", id.0),
            LedgerError::KeyMismatch { expected, found } => {
                write!(f, "amendment key {found:?} does not match {expected:?}")
            }
            LedgerError::KnownBeforeOriginal => {
                f.write_str("an amendment cannot be known before the fact it corrects")
            }
        }
    }
}

impl std::error::Error for LedgerError {}

#[derive(Debug, Clone, Default)]
pub struct Ledger<T> {
    facts: Vec<Fact<T>>,
}

impl<T> Ledger<T> {
    pub fn new() -> Self {
        Ledger { facts: Vec::new() }
    }

    pub fn len(&self) -> usize {
        self.facts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.facts.is_empty()
    }

    pub fn get(&self, id: FactId) -> Option<&Fact<T>> {
        self.facts.get(id.0)
    }

    /// Appends a fact. Amendments are checked against what they supersede.
    pub fn append(&mut self, fact: Fact<T>) -> Result<FactId, LedgerError> {
        if let Some(prev_id) = fact.supersedes {
            let prev = self.get(prev_id).ok_or(LedgerError::UnknownFact(prev_id))?;
            if prev.key != fact.key {
                return Err(LedgerError::KeyMismatch {
                    expected: prev.key.clone(),
                    found: fact.key,
                });
            }
            if fact.known_on < prev.known_on {
                return Err(LedgerError::KnownBeforeOriginal);
            }
        }
        self.facts.push(fact);
        Ok(FactId(self.facts.len() - 1))
    }

    /// The latest version of `key` that the public could know on `as_of`.
    ///
    /// "Latest" means the most recently known; ties go to the later append.
    pub fn as_of(&self, key: &str, as_of: Date) -> Option<&Fact<T>> {
        self.facts
            .iter()
            .filter(|f| f.key == key && f.known_on <= as_of)
            .max_by_key(|f| f.known_on)
    }

    /// Every version of `key`, in the order they were appended.
    pub fn history<'a>(&'a self, key: &'a str) -> impl Iterator<Item = &'a Fact<T>> + 'a {
        self.facts.iter().filter(move |f| f.key == key)
    }

    /// All facts known on `as_of`, latest version per key.
    pub fn snapshot(&self, as_of: Date) -> Vec<&Fact<T>> {
        // A single pass preserves append order for ties and key order for output.
        let mut latest = std::collections::BTreeMap::<&str, &Fact<T>>::new();
        for fact in self.facts.iter().filter(|f| f.known_on <= as_of) {
            if latest
                .get(fact.key.as_str())
                .is_none_or(|old| old.known_on <= fact.known_on)
            {
                latest.insert(&fact.key, fact);
            }
        }
        latest.into_values().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> Date {
        Date::from_ymd(y, m, day).unwrap()
    }

    fn fact(value: f64, known_on: Date, supersedes: Option<FactId>) -> Fact<f64> {
        Fact {
            key: "holding:0009000001:0009999901".into(),
            value,
            valid_on: d(2026, 3, 2),
            known_on,
            source: "test".into(),
            supersedes,
        }
    }

    #[test]
    fn amendment_does_not_rewrite_the_past() {
        let mut ledger = Ledger::new();
        let original = ledger.append(fact(45_000.0, d(2026, 3, 4), None)).unwrap();
        ledger
            .append(fact(46_000.0, d(2026, 4, 10), Some(original)))
            .unwrap();

        let key = "holding:0009000001:0009999901";
        assert_eq!(ledger.as_of(key, d(2026, 3, 3)), None);
        assert_eq!(ledger.as_of(key, d(2026, 3, 31)).unwrap().value, 45_000.0);
        assert_eq!(ledger.as_of(key, d(2026, 4, 10)).unwrap().value, 46_000.0);
        assert_eq!(ledger.history(key).count(), 2);
        assert_eq!(ledger.snapshot(d(2026, 3, 31)).len(), 1);
    }

    #[test]
    fn replay_matches_point_queries_across_ties_and_late_imports() {
        let mut ledger = Ledger::new();
        let day = |n| d(2026, 3, n);
        let mut insert = |key: &str, value, date, previous| {
            let mut row = fact(value, day(date), previous);
            row.key = key.to_owned();
            ledger.append(row).unwrap()
        };
        let original = insert("b", 8200.0, 4, None);
        let amendment = insert("b", 8500.0, 10, Some(original));
        insert("a", 90.0, 6, None);
        insert("b", 8600.0, 10, Some(amendment));
        insert("b", 8000.0, 3, None);
        for date in [2, 3, 4, 6, 9, 10, 11] {
            let expected: Vec<_> = ["a", "b"]
                .into_iter()
                .filter_map(|key| ledger.as_of(key, day(date)))
                .collect();
            assert_eq!(ledger.snapshot(day(date)), expected);
        }
        assert_eq!(ledger.snapshot(day(9))[1].value, 8200.0);
        assert_eq!(ledger.snapshot(day(10))[1].value, 8600.0);
    }

    #[test]
    fn rejects_bad_amendments() {
        let mut ledger = Ledger::new();
        let original = ledger.append(fact(1.0, d(2026, 3, 4), None)).unwrap();
        assert_eq!(
            ledger.append(fact(2.0, d(2026, 3, 1), Some(original))),
            Err(LedgerError::KnownBeforeOriginal)
        );
        assert_eq!(
            ledger.append(fact(2.0, d(2026, 3, 9), Some(FactId(7)))),
            Err(LedgerError::UnknownFact(FactId(7)))
        );
        let mut other = fact(2.0, d(2026, 3, 9), Some(original));
        other.key = "something-else".into();
        assert!(matches!(
            ledger.append(other),
            Err(LedgerError::KeyMismatch { .. })
        ));
    }

    #[test]
    fn large_synthetic_ledger_snapshot_matches_point_queries() {
        let mut ledger = Ledger::new();
        let keys: Vec<String> = (0..100).map(|i| format!("holding:{i:04}")).collect();
        let mut latest_id: Vec<Option<FactId>> = vec![None; keys.len()];
        let mut latest_day: Vec<u32> = vec![0; keys.len()];

        // 2,000 facts across 100 keys including out-of-order late imports and same-day ties.
        for step in 0..2_000_usize {
            let idx = (step * 37) % keys.len();
            let day = 1 + ((step * 13) % 28) as u32;
            let supersedes = if day >= latest_day[idx] {
                latest_id[idx]
            } else {
                None
            };
            let mut row = fact(step as f64, d(2026, 3, day), supersedes);
            row.key = keys[idx].clone();
            let id = ledger.append(row).unwrap();
            if day >= latest_day[idx] {
                latest_day[idx] = day;
                latest_id[idx] = Some(id);
            }
        }

        for check_day in [1, 7, 14, 21, 28] {
            let as_of = d(2026, 3, check_day);
            let first = ledger.snapshot(as_of);
            let second = ledger.snapshot(as_of);
            assert_eq!(first, second);
            let expected: Vec<_> = keys.iter().filter_map(|k| ledger.as_of(k, as_of)).collect();
            assert_eq!(first, expected);
        }
    }
}
