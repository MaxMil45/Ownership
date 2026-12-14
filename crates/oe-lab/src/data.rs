//! Inputs of a backtest: signals, price series, delistings, placebo pools.

use oe_core::date::Date;
use std::collections::{BTreeMap, HashMap};

/// An attribute value of a signal, as filed and known on `known_on`.
#[derive(Debug, Clone, PartialEq)]
pub enum Val {
    Num(f64),
    Text(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SizeBand {
    Large,
    Mid,
    Small,
}

impl SizeBand {
    /// `large`, `mid`; anything else (small, micro, unknown) is the costly band.
    pub fn parse(text: &str) -> SizeBand {
        match text {
            "large" => SizeBand::Large,
            "mid" => SizeBand::Mid,
            _ => SizeBand::Small,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            SizeBand::Large => "large",
            SizeBand::Mid => "mid",
            SizeBand::Small => "small",
        }
    }
}

/// One filing-derived event for one issuer, known on a given Eastern day.
#[derive(Debug, Clone)]
pub struct SignalRow {
    pub issuer_cik: i64,
    pub known_on: Date,
    pub family: String,
    /// The receipt: an accession number or alert key.
    pub reference: String,
    pub attrs: BTreeMap<String, Val>,
}

impl SignalRow {
    pub fn num(&self, key: &str) -> Option<f64> {
        match self.attrs.get(key) {
            Some(Val::Num(x)) => Some(*x),
            _ => None,
        }
    }

    pub fn text(&self, key: &str) -> Option<&str> {
        match self.attrs.get(key) {
            Some(Val::Text(s)) => Some(s),
            _ => None,
        }
    }

    pub fn size_band(&self) -> SizeBand {
        SizeBand::parse(self.text("size_band").unwrap_or("small"))
    }
}

/// Daily closes, ascending by day (split-adjusted, as imported).
#[derive(Debug, Clone, Default)]
pub struct PriceSeries {
    pub days: Vec<Date>,
    pub close: Vec<f64>,
    pub volume: Vec<Option<f64>>,
}

impl PriceSeries {
    pub fn new(days: Vec<Date>, close: Vec<f64>, volume: Vec<Option<f64>>) -> PriceSeries {
        assert!(days.len() == close.len() && days.len() == volume.len());
        PriceSeries {
            days,
            close,
            volume,
        }
    }

    pub fn len(&self) -> usize {
        self.days.len()
    }

    pub fn is_empty(&self) -> bool {
        self.days.is_empty()
    }

    /// Index of the first trading day strictly after `d`.
    pub fn first_after(&self, d: Date) -> Option<usize> {
        let i = self.days.partition_point(|x| *x <= d);
        (i < self.days.len()).then_some(i)
    }

    /// Index of the last trading day on or before `d`.
    pub fn last_at_or_before(&self, d: Date) -> Option<usize> {
        let i = self.days.partition_point(|x| *x <= d);
        i.checked_sub(1)
    }

    /// Median of close x volume over the 20 days ending at index `end`
    /// (inclusive); `None` unless all 20 days carry a volume.
    pub fn median_dollar_volume_20d(&self, end: usize) -> Option<f64> {
        if end + 1 < 20 || end >= self.len() {
            return None;
        }
        let mut v = Vec::with_capacity(20);
        for i in end + 1 - 20..=end {
            v.push(self.close[i] * self.volume[i]?);
        }
        v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        Some((v[9] + v[10]) / 2.0)
    }
}

/// Issuers with an `ok` series, by year, month and size band: the pool the
/// placebo draws from.
#[derive(Debug, Clone, Default)]
pub struct BandPool {
    pub by_month_band: HashMap<(i32, u32, SizeBand), Vec<i64>>,
}

impl BandPool {
    pub fn get(&self, year: i32, month: u32, band: SizeBand) -> &[i64] {
        self.by_month_band
            .get(&(year, month, band))
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }
}

/// Everything a backtest reads. The caller decides which issuers are
/// priceable: `prices` holds only series that passed the insider-price check.
#[derive(Debug, Clone, Default)]
pub struct Inputs {
    pub signals: Vec<SignalRow>,
    pub prices: HashMap<i64, PriceSeries>,
    pub spy: PriceSeries,
    /// Delisting-type filings (8-K 1.03/3.01, Form 15/25) per issuer,
    /// by the day each became public, ascending.
    pub delistings: HashMap<i64, Vec<Date>>,
    pub pool: BandPool,
}
