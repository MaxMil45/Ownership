//! The strategy grammar (`lab/method.v1.md` section 1): parse, validate,
//! canonical form and hash. A closed set of fields per family; anything
//! unknown is an error, never ignored.

use crate::data::{SignalRow, Val};
use oe_core::sha256::sha256_hex;
use oe_edgar::json::{self, Json};
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StrategyError(pub String);

impl fmt::Display for StrategyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "strategy: {}", self.0)
    }
}

impl std::error::Error for StrategyError {}

fn bad<T>(msg: impl Into<String>) -> Result<T, StrategyError> {
    Err(StrategyError(msg.into()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Num,
    Text,
}

/// Every signal family the grammar knows.
pub const FAMILIES: &[&str] = &[
    "insider.buy",
    "insider.sale",
    "insider.cluster_buy",
    "insider.planned_sale",
    "insider.plan_terminated",
    "activist.new_13d",
    "activist.passive_to_active",
    "activist.proxy_contest",
    "fund.new_position",
    "official.buy",
    "official.sale",
];

/// Families that need the maintainer's Congress decision (ADR 0018 item 5).
pub fn is_congress(family: &str) -> bool {
    family.starts_with("official.")
}

const COMMON: &[(&str, Kind)] = &[("size_band", Kind::Text), ("sic_division", Kind::Text)];

/// The fields a family's signals carry (besides the common two).
pub fn family_fields(family: &str) -> Option<Vec<(&'static str, Kind)>> {
    let own: &[(&'static str, Kind)] = match family {
        "insider.buy" => &[
            ("role_group", Kind::Text),
            ("value_usd", Kind::Num),
            ("first_buy_in_days", Kind::Num),
        ],
        "insider.sale" => &[
            ("role_group", Kind::Text),
            ("value_usd", Kind::Num),
            ("first_sale_in_days", Kind::Num),
        ],
        "insider.cluster_buy" => &[("buyers", Kind::Num), ("value_usd", Kind::Num)],
        "insider.planned_sale" => &[
            ("value_usd", Kind::Num),
            ("is_first", Kind::Num),
            ("is_routine", Kind::Num),
        ],
        "insider.plan_terminated" => &[("within_cooling_off", Kind::Num), ("plan_days", Kind::Num)],
        "activist.new_13d" => &[("intent", Kind::Text), ("percent", Kind::Num)],
        "activist.passive_to_active" => &[("percent", Kind::Num)],
        "activist.proxy_contest" => &[("earlier_filings", Kind::Num)],
        "fund.new_position" => &[
            ("manager", Kind::Text),
            ("value_usd", Kind::Num),
            ("pct_of_company", Kind::Num),
        ],
        "official.buy" | "official.sale" => &[("member", Kind::Text), ("value_usd", Kind::Num)],
        _ => return None,
    };
    let mut v: Vec<(&'static str, Kind)> = own.to_vec();
    v.extend_from_slice(COMMON);
    Some(v)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Eq,
    Ne,
    Ge,
    Le,
    Gt,
    Lt,
    In,
    NotIn,
}

impl Op {
    fn parse(s: &str) -> Option<Op> {
        Some(match s {
            "==" => Op::Eq,
            "!=" => Op::Ne,
            ">=" => Op::Ge,
            "<=" => Op::Le,
            ">" => Op::Gt,
            "<" => Op::Lt,
            "in" => Op::In,
            "not_in" => Op::NotIn,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Op::Eq => "==",
            Op::Ne => "!=",
            Op::Ge => ">=",
            Op::Le => "<=",
            Op::Gt => ">",
            Op::Lt => "<",
            Op::In => "in",
            Op::NotIn => "not_in",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum FilterValue {
    Num(f64),
    Text(String),
    TextList(Vec<String>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Filter {
    pub field: String,
    pub op: Op,
    pub value: FilterValue,
}

impl Filter {
    /// A signal missing the field never passes.
    pub fn passes(&self, s: &SignalRow) -> bool {
        let Some(v) = s.attrs.get(&self.field) else {
            return false;
        };
        match (v, &self.value) {
            (Val::Num(x), FilterValue::Num(y)) => match self.op {
                Op::Eq => x == y,
                Op::Ne => x != y,
                Op::Ge => x >= y,
                Op::Le => x <= y,
                Op::Gt => x > y,
                Op::Lt => x < y,
                _ => false,
            },
            (Val::Text(x), FilterValue::Text(y)) => match self.op {
                Op::Eq => x == y,
                Op::Ne => x != y,
                _ => false,
            },
            (Val::Text(x), FilterValue::TextList(list)) => match self.op {
                Op::In => list.iter().any(|y| y == x),
                Op::NotIn => !list.iter().any(|y| y == x),
                _ => false,
            },
            _ => false,
        }
    }

    fn sort_key(&self) -> String {
        format!(
            "{}|{}|{}",
            self.field,
            self.op.name(),
            value_json(&self.value)
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Combine {
    pub within_days: u32,
    pub require_families: Vec<String>,
    pub min_count: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Rank {
    /// A numeric field of the family, or `known_on` (newest first when desc).
    pub by: String,
    pub descending: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Portfolio {
    pub max_positions: u32,
    pub hold_trading_days: u32,
    pub max_new_per_month: Option<u32>,
    pub one_position_per_issuer: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UniverseRules {
    pub min_price: f64,
    pub min_dollar_volume_20d: f64,
    pub exclude_sic_divisions: Vec<String>,
}

/// Round-trip cost fractions by size band.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Costs {
    pub large: f64,
    pub mid: f64,
    pub small: f64,
    pub explicit: bool,
}

impl Costs {
    pub const DEFAULT: Costs = Costs {
        large: 0.004,
        mid: 0.010,
        small: 0.025,
        explicit: false,
    };

    pub fn round_trip(&self, band: crate::data::SizeBand) -> f64 {
        match band {
            crate::data::SizeBand::Large => self.large,
            crate::data::SizeBand::Mid => self.mid,
            crate::data::SizeBand::Small => self.small,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Strategy {
    pub name: String,
    pub family: String,
    pub filters: Vec<Filter>,
    pub combine: Option<Combine>,
    pub rank: Rank,
    pub portfolio: Portfolio,
    pub universe: UniverseRules,
    pub costs: Costs,
}

fn num_field(obj: &Json, key: &str) -> Result<Option<f64>, StrategyError> {
    match obj.get(key) {
        None | Some(Json::Null) => Ok(None),
        Some(Json::Number(n)) if n.is_finite() => Ok(Some(*n)),
        Some(_) => bad(format!("`{key}` must be a number")),
    }
}

fn int_field(obj: &Json, key: &str, lo: u32, hi: u32) -> Result<Option<u32>, StrategyError> {
    match num_field(obj, key)? {
        None => Ok(None),
        Some(n) if n.fract() == 0.0 && n >= lo as f64 && n <= hi as f64 => Ok(Some(n as u32)),
        Some(_) => bad(format!("`{key}` must be a whole number from {lo} to {hi}")),
    }
}

fn check_keys(obj: &Json, allowed: &[&str], what: &str) -> Result<(), StrategyError> {
    let Some(pairs) = obj.as_object() else {
        return bad(format!("{what} must be an object"));
    };
    for (k, _) in pairs {
        if !allowed.contains(&k.as_str()) {
            return bad(format!("unknown key `{k}` in {what}"));
        }
    }
    Ok(())
}

impl Strategy {
    pub fn from_json(text: &str) -> Result<Strategy, StrategyError> {
        let doc = json::parse(text).map_err(|e| StrategyError(e.to_string()))?;
        Strategy::from_value(&doc)
    }

    pub fn from_value(doc: &Json) -> Result<Strategy, StrategyError> {
        check_keys(
            doc,
            &[
                "grammar",
                "name",
                "signal",
                "filters",
                "combine",
                "rank",
                "portfolio",
                "universe",
                "costs",
            ],
            "the strategy",
        )?;
        if doc.get("grammar").and_then(Json::as_f64) != Some(1.0) {
            return bad("`grammar` must be 1");
        }
        let name = doc
            .get("name")
            .and_then(Json::as_str)
            .ok_or_else(|| StrategyError("`name` is required".into()))?
            .to_string();
        if name.is_empty()
            || name.len() > 60
            || !name.chars().all(|c| {
                c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.' || c == '_'
            })
        {
            return bad("`name` must be 1-60 characters of a-z, 0-9, - . _");
        }
        let signal = doc
            .get("signal")
            .ok_or_else(|| StrategyError("`signal` is required".into()))?;
        check_keys(signal, &["family"], "`signal`")?;
        let family = signal
            .get("family")
            .and_then(Json::as_str)
            .ok_or_else(|| StrategyError("`signal.family` is required".into()))?
            .to_string();
        let Some(fields) = family_fields(&family) else {
            return bad(format!("unknown family `{family}`"));
        };

        let mut filters = Vec::new();
        if let Some(list) = doc.get("filters") {
            let Some(items) = list.as_array() else {
                return bad("`filters` must be a list");
            };
            for f in items {
                check_keys(f, &["field", "op", "value"], "a filter")?;
                let field = f
                    .get("field")
                    .and_then(Json::as_str)
                    .ok_or_else(|| StrategyError("a filter needs `field`".into()))?;
                let Some((_, kind)) = fields.iter().find(|(n, _)| *n == field) else {
                    return bad(format!("`{field}` is not a field of {family}"));
                };
                let op_text = f
                    .get("op")
                    .and_then(Json::as_str)
                    .ok_or_else(|| StrategyError("a filter needs `op`".into()))?;
                let op = Op::parse(op_text)
                    .ok_or_else(|| StrategyError(format!("unknown operator `{op_text}`")))?;
                let raw = f
                    .get("value")
                    .ok_or_else(|| StrategyError("a filter needs `value`".into()))?;
                let value = match (kind, op) {
                    (Kind::Num, Op::In | Op::NotIn)
                    | (Kind::Text, Op::Ge | Op::Le | Op::Gt | Op::Lt) => {
                        return bad(format!("operator `{op_text}` does not fit `{field}`"));
                    }
                    (Kind::Num, _) => match raw {
                        Json::Number(n) if n.is_finite() => FilterValue::Num(*n),
                        _ => return bad(format!("`{field}` compares with a number")),
                    },
                    (Kind::Text, Op::Eq | Op::Ne) => match raw {
                        Json::String(s) => FilterValue::Text(s.clone()),
                        _ => return bad(format!("`{field}` compares with text")),
                    },
                    (Kind::Text, _) => match raw.as_str_vec() {
                        Some(v) if !v.is_empty() => {
                            FilterValue::TextList(v.into_iter().map(String::from).collect())
                        }
                        _ => return bad(format!("`{field}` needs a non-empty list of text")),
                    },
                };
                filters.push(Filter {
                    field: field.to_string(),
                    op,
                    value,
                });
            }
        }
        filters.sort_by_key(|f| f.sort_key());

        let combine = match doc.get("combine") {
            None | Some(Json::Null) => None,
            Some(c) => {
                check_keys(
                    c,
                    &["within_days", "require_families", "min_count"],
                    "`combine`",
                )?;
                let within_days = int_field(c, "within_days", 1, 365)?
                    .ok_or_else(|| StrategyError("`combine.within_days` is required".into()))?;
                let min_count = int_field(c, "min_count", 1, 50)?
                    .ok_or_else(|| StrategyError("`combine.min_count` is required".into()))?;
                let fams = c
                    .get("require_families")
                    .and_then(Json::as_str_vec)
                    .ok_or_else(|| {
                        StrategyError("`combine.require_families` must be a list".into())
                    })?;
                if fams.is_empty() {
                    return bad("`combine.require_families` must not be empty");
                }
                let mut require: Vec<String> = Vec::new();
                for f in fams {
                    if !FAMILIES.contains(&f) {
                        return bad(format!("unknown family `{f}` in `combine`"));
                    }
                    if !require.iter().any(|x| x == f) {
                        require.push(f.to_string());
                    }
                }
                require.sort();
                Some(Combine {
                    within_days,
                    require_families: require,
                    min_count,
                })
            }
        };

        let rank = match doc.get("rank") {
            None | Some(Json::Null) => Rank {
                by: "known_on".into(),
                descending: true,
            },
            Some(r) => {
                check_keys(r, &["by", "order"], "`rank`")?;
                let by = r
                    .get("by")
                    .and_then(Json::as_str)
                    .ok_or_else(|| StrategyError("`rank.by` is required".into()))?;
                if by != "known_on" && !fields.iter().any(|(n, k)| *n == by && *k == Kind::Num) {
                    return bad(format!(
                        "`rank.by` must be `known_on` or a numeric field of {family}"
                    ));
                }
                let descending = match r.get("order").and_then(Json::as_str) {
                    None | Some("desc") => true,
                    Some("asc") => false,
                    Some(_) => return bad("`rank.order` must be asc or desc"),
                };
                Rank {
                    by: by.to_string(),
                    descending,
                }
            }
        };

        let p = doc
            .get("portfolio")
            .ok_or_else(|| StrategyError("`portfolio` is required".into()))?;
        check_keys(
            p,
            &[
                "max_positions",
                "weight",
                "hold_trading_days",
                "max_new_per_month",
                "one_position_per_issuer",
            ],
            "`portfolio`",
        )?;
        if let Some(w) = p.get("weight") {
            if w.as_str() != Some("equal") {
                return bad("`portfolio.weight` must be \"equal\" in grammar 1");
            }
        }
        let max_positions = int_field(p, "max_positions", 1, 200)?
            .ok_or_else(|| StrategyError("`portfolio.max_positions` is required".into()))?;
        let hold_trading_days = int_field(p, "hold_trading_days", 1, 756)?
            .ok_or_else(|| StrategyError("`portfolio.hold_trading_days` is required".into()))?;
        let max_new_per_month = int_field(p, "max_new_per_month", 1, 1000)?;
        let one_position_per_issuer = match p.get("one_position_per_issuer") {
            None => true,
            Some(Json::Bool(b)) => *b,
            Some(_) => return bad("`one_position_per_issuer` must be true or false"),
        };

        let universe = match doc.get("universe") {
            None | Some(Json::Null) => UniverseRules {
                min_price: 2.0,
                min_dollar_volume_20d: 250_000.0,
                exclude_sic_divisions: vec![],
            },
            Some(u) => {
                check_keys(
                    u,
                    &[
                        "min_price",
                        "min_dollar_volume_20d",
                        "exclude_sic_divisions",
                    ],
                    "`universe`",
                )?;
                let min_price = num_field(u, "min_price")?.unwrap_or(2.0);
                let dv = num_field(u, "min_dollar_volume_20d")?.unwrap_or(250_000.0);
                if min_price < 0.0 || dv < 0.0 {
                    return bad("`universe` limits cannot be negative");
                }
                let mut ex: Vec<String> = match u.get("exclude_sic_divisions") {
                    None => vec![],
                    Some(l) => l
                        .as_str_vec()
                        .ok_or_else(|| {
                            StrategyError("`exclude_sic_divisions` must be a list of text".into())
                        })?
                        .into_iter()
                        .map(String::from)
                        .collect(),
                };
                ex.sort();
                ex.dedup();
                UniverseRules {
                    min_price,
                    min_dollar_volume_20d: dv,
                    exclude_sic_divisions: ex,
                }
            }
        };

        let costs = match doc.get("costs") {
            None | Some(Json::Null) => Costs::DEFAULT,
            Some(c) => {
                check_keys(c, &["model", "large", "mid", "small"], "`costs`")?;
                match c.get("model").and_then(Json::as_str) {
                    Some("size_band_default") | None => Costs::DEFAULT,
                    Some("explicit") => {
                        let get = |k: &str| -> Result<f64, StrategyError> {
                            let v = num_field(c, k)?.ok_or_else(|| {
                                StrategyError(format!("explicit costs need `{k}`"))
                            })?;
                            if !(0.0..=0.2).contains(&v) {
                                return bad(format!(
                                    "`{k}` must be a round-trip cost from 0 to 0.2"
                                ));
                            }
                            Ok(v)
                        };
                        Costs {
                            large: get("large")?,
                            mid: get("mid")?,
                            small: get("small")?,
                            explicit: true,
                        }
                    }
                    Some(other) => return bad(format!("unknown cost model `{other}`")),
                }
            }
        };

        Ok(Strategy {
            name,
            family,
            filters,
            combine,
            rank,
            portfolio: Portfolio {
                max_positions,
                hold_trading_days,
                max_new_per_month,
                one_position_per_issuer,
            },
            universe,
            costs,
        })
    }

    /// The canonical JSON (keys sorted, defaults filled in, no name).
    pub fn canonical_json(&self) -> String {
        let mut o = String::new();
        o.push('{');
        // combine
        if let Some(c) = &self.combine {
            o.push_str(&format!(
                "\"combine\":{{\"min_count\":{},\"require_families\":{},\"within_days\":{}}},",
                c.min_count,
                list_json(&c.require_families),
                c.within_days
            ));
        }
        // costs
        if self.costs.explicit {
            o.push_str(&format!(
                "\"costs\":{{\"large\":{},\"mid\":{},\"model\":\"explicit\",\"small\":{}}},",
                self.costs.large, self.costs.mid, self.costs.small
            ));
        } else {
            o.push_str("\"costs\":{\"model\":\"size_band_default\"},");
        }
        // filters
        o.push_str("\"filters\":[");
        for (i, f) in self.filters.iter().enumerate() {
            if i > 0 {
                o.push(',');
            }
            o.push_str(&format!(
                "{{\"field\":{},\"op\":\"{}\",\"value\":{}}}",
                esc(&f.field),
                f.op.name(),
                value_json(&f.value)
            ));
        }
        o.push_str("],\"grammar\":1,");
        // portfolio
        o.push_str(&format!(
            "\"portfolio\":{{\"hold_trading_days\":{},\"max_new_per_month\":{},\"max_positions\":{},\"one_position_per_issuer\":{},\"weight\":\"equal\"}},",
            self.portfolio.hold_trading_days,
            self.portfolio
                .max_new_per_month
                .map(|n| n.to_string())
                .unwrap_or_else(|| "null".into()),
            self.portfolio.max_positions,
            self.portfolio.one_position_per_issuer
        ));
        o.push_str(&format!(
            "\"rank\":{{\"by\":{},\"order\":\"{}\"}},",
            esc(&self.rank.by),
            if self.rank.descending { "desc" } else { "asc" }
        ));
        o.push_str(&format!("\"signal\":{{\"family\":{}}},", esc(&self.family)));
        o.push_str(&format!(
            "\"universe\":{{\"exclude_sic_divisions\":{},\"min_dollar_volume_20d\":{},\"min_price\":{}}}",
            list_json(&self.universe.exclude_sic_divisions),
            self.universe.min_dollar_volume_20d,
            self.universe.min_price
        ));
        o.push('}');
        o
    }

    /// SHA-256 of the canonical JSON: same hash, same strategy.
    pub fn hash(&self) -> String {
        sha256_hex(self.canonical_json().as_bytes())
    }

    /// The seed for this strategy's random draws (placebo, bootstrap).
    pub fn seed(&self) -> u64 {
        u64::from_str_radix(&self.hash()[..16], 16).unwrap_or(1)
    }

    /// Does the signal pass this strategy's filters?
    pub fn selects(&self, s: &SignalRow) -> bool {
        s.family == self.family && self.filters.iter().all(|f| f.passes(s))
    }
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn list_json(items: &[String]) -> String {
    let parts: Vec<String> = items.iter().map(|s| esc(s)).collect();
    format!("[{}]", parts.join(","))
}

fn value_json(v: &FilterValue) -> String {
    match v {
        FilterValue::Num(n) => format!("{n}"),
        FilterValue::Text(s) => esc(s),
        FilterValue::TextList(l) => {
            let mut sorted = l.clone();
            sorted.sort();
            sorted.dedup();
            list_json(&sorted)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = r#"{
      "grammar": 1, "name": "ceo-cfo-buys",
      "signal": {"family": "insider.buy"},
      "filters": [
        {"field": "role_group", "op": "in", "value": ["ceo", "cfo"]},
        {"field": "value_usd", "op": ">=", "value": 100000}
      ],
      "portfolio": {"max_positions": 20, "hold_trading_days": 126}
    }"#;

    #[test]
    fn parses_and_fills_defaults() {
        let s = Strategy::from_json(BASE).unwrap();
        assert_eq!(s.family, "insider.buy");
        assert_eq!(s.filters.len(), 2);
        assert_eq!(s.universe.min_price, 2.0);
        assert!(s.portfolio.one_position_per_issuer);
        assert_eq!(s.costs, Costs::DEFAULT);
    }

    #[test]
    fn hash_ignores_order_and_name_but_not_values() {
        let a = Strategy::from_json(BASE).unwrap();
        let reordered = r#"{
          "portfolio": {"hold_trading_days": 126, "max_positions": 20},
          "filters": [
            {"value": 100000, "op": ">=", "field": "value_usd"},
            {"value": ["cfo", "ceo"], "op": "in", "field": "role_group"}
          ],
          "signal": {"family": "insider.buy"}, "name": "other-name", "grammar": 1
        }"#;
        let b = Strategy::from_json(reordered).unwrap();
        assert_eq!(a.hash(), b.hash());
        let changed = BASE.replace("100000", "100001");
        assert_ne!(a.hash(), Strategy::from_json(&changed).unwrap().hash());
        let longer = BASE.replace("126", "127");
        assert_ne!(a.hash(), Strategy::from_json(&longer).unwrap().hash());
    }

    #[test]
    fn unknown_things_are_errors_not_ignored() {
        let unknown_field = BASE.replace("role_group", "ceo_name");
        assert!(Strategy::from_json(&unknown_field).is_err());
        let unknown_key = BASE.replace("\"grammar\": 1,", "\"grammar\": 1, \"leverage\": 2,");
        assert!(Strategy::from_json(&unknown_key).is_err());
        let unknown_family = BASE.replace("insider.buy", "insider.moon");
        assert!(Strategy::from_json(&unknown_family).is_err());
        let wrong_op = BASE.replace("\"in\"", "\">=\"");
        assert!(Strategy::from_json(&wrong_op).is_err());
        let field_of_other_family = BASE.replace("insider.buy", "activist.new_13d");
        assert!(Strategy::from_json(&field_of_other_family).is_err());
        let no_hold = r#"{"grammar":1,"name":"x","signal":{"family":"insider.buy"},"portfolio":{"max_positions":5}}"#;
        assert!(Strategy::from_json(no_hold).is_err());
    }

    #[test]
    fn filters_pass_and_missing_fields_fail() {
        let s = Strategy::from_json(BASE).unwrap();
        let mut row = SignalRow {
            issuer_cik: 1,
            known_on: "2020-01-02".parse().unwrap(),
            family: "insider.buy".into(),
            reference: "a".into(),
            attrs: Default::default(),
        };
        assert!(!s.selects(&row));
        row.attrs
            .insert("role_group".into(), Val::Text("ceo".into()));
        row.attrs.insert("value_usd".into(), Val::Num(150_000.0));
        assert!(s.selects(&row));
        row.attrs.insert("value_usd".into(), Val::Num(99_999.0));
        assert!(!s.selects(&row));
    }
}
