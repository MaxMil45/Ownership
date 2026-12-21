//! JSON for GET /v1/officials/rankings and /v1/officials/committees.

use super::json::opt_str;
use oe_alerts::render::json_string;
use oe_store::{
    CommitteeChoices, CompanyRank, MemberCommittee, MemberCommittees, RankMember, RankOrder,
    RankSide, Ranking, Seat, SectorRank, SideFigures,
};

pub(crate) const USE_LIMITS: &str =
    "House financial disclosure reports may not be used commercially (5 U.S.C. 13107).";

pub(crate) const RANKING_NOTE: &str = "Ranked by trades as reported, which can be up to 45 days after they happened, in dollar ranges (not exact amounts). Each figure counts a report line once; it says nothing about why anyone traded.";

pub(crate) const COMMITTEE_NOTE: &str = "A committee filter selects members who sit on that committee at the snapshot date, not when they traded. It does not link a trade to the committee's work.";

pub(crate) fn side_word(s: RankSide) -> &'static str {
    match s {
        RankSide::Buy => "buy",
        RankSide::Sale => "sale",
    }
}

pub(crate) fn order_word(o: RankOrder) -> &'static str {
    match o {
        RankOrder::Members => "members",
        RankOrder::Trades => "trades",
        RankOrder::Value => "value",
    }
}

fn members(v: &[RankMember]) -> String {
    let items: Vec<String> = v
        .iter()
        .map(|m| {
            format!(
                "{{\"bioguide\":{},\"name\":{},\"trades\":{}}}",
                json_string(&m.bioguide),
                json_string(&m.name),
                m.trades
            )
        })
        .collect();
    format!("[{}]", items.join(","))
}

/// `"buys":..,"buyers":..,"buy_low":..` for one side.
fn side(prefix: &str, count: &str, people: &str, f: &SideFigures) -> String {
    format!(
        "\"{count}\":{},\"{people}\":{},\"{prefix}_low\":{},\"{prefix}_high\":{},\"{prefix}_open\":{}",
        f.trades, f.members, f.low, f.high, f.open
    )
}

fn company(c: &CompanyRank) -> String {
    format!(
        "{{\"issuer_cik\":{},\"ticker\":{},\"tickers\":[{}],\"name\":{},\"sector\":{},\"sector_name\":{},\"sic_description\":{},{},{},\"latest\":{},\"top_buyers\":{},\"top_sellers\":{}}}",
        c.cik.map_or("null".into(), |v| v.to_string()),
        opt_str(c.ticker.as_deref()),
        c.tickers
            .iter()
            .map(|t| json_string(t))
            .collect::<Vec<_>>()
            .join(","),
        json_string(&c.name),
        json_string(&c.sector),
        json_string(&c.sector_name),
        opt_str(c.sic_description.as_deref()),
        side("buy", "buys", "buyers", &c.buy),
        side("sale", "sales", "sellers", &c.sale),
        opt_str(c.latest.as_deref()),
        members(&c.top_buyers),
        members(&c.top_sellers)
    )
}

fn sector(s: &SectorRank) -> String {
    format!(
        "{{\"sector\":{},\"name\":{},\"companies\":{},{},{}}}",
        json_string(&s.letter),
        json_string(&s.name),
        s.companies,
        side("buy", "buys", "buyers", &s.buy),
        side("sale", "sales", "sellers", &s.sale)
    )
}

pub(crate) fn ranking_json(r: &Ranking) -> String {
    let f = &r.filter;
    let companies: Vec<String> = r.companies.iter().map(company).collect();
    let sectors: Vec<String> = r.sectors.iter().map(sector).collect();
    format!(
        "{{\"side\":{},\"order\":{},\"since\":{},\"until\":{},\"owner\":{},\"committee\":{},\"sector\":{},\"limit\":{},\"counted\":{},\"repeats_merged\":{},\"left_out\":{{\"no_company\":{},\"after_report\":{},\"exchanges\":{},\"not_linked\":{}}},\"total_buys\":{},\"total_sales\":{},\"companies_total\":{},\"companies\":[{}],\"sectors\":[{}],\"committee_as_of\":{},\"committee_note\":{},\"note\":{},\"use_limits\":{}}}",
        json_string(side_word(f.side)),
        json_string(order_word(f.order)),
        opt_str(f.since.as_deref()),
        opt_str(f.until.as_deref()),
        opt_str(f.owner.as_deref()),
        opt_str(f.committee.as_deref()),
        opt_str(f.sector.as_deref()),
        f.limit,
        r.counted,
        r.repeats_merged,
        r.left_out.no_company,
        r.left_out.after_report,
        r.left_out.exchanges,
        r.left_out.not_linked,
        r.total_buys,
        r.total_sales,
        r.companies_total,
        companies.join(","),
        sectors.join(","),
        opt_str(r.committee_as_of.as_deref()),
        json_string(COMMITTEE_NOTE),
        json_string(RANKING_NOTE),
        json_string(USE_LIMITS)
    )
}

pub(crate) fn committee_choices_json(c: &CommitteeChoices) -> String {
    let items: Vec<String> = c
        .committees
        .iter()
        .map(|x| {
            format!(
                "{{\"id\":{},\"name\":{},\"chamber\":{},\"members\":{},\"traded\":{}}}",
                json_string(&x.id),
                json_string(&x.name),
                json_string(&x.chamber),
                x.members,
                x.traded
            )
        })
        .collect();
    format!(
        "{{\"as_of\":{},\"committees\":[{}],\"note\":{},\"use_limits\":{}}}",
        opt_str(c.as_of.as_deref()),
        items.join(","),
        json_string(COMMITTEE_NOTE),
        json_string(USE_LIMITS)
    )
}

fn seat(s: &Seat, subs: Option<&[Seat]>) -> String {
    let nested = subs.map_or(String::new(), |v| {
        let items: Vec<String> = v.iter().map(|x| seat(x, None)).collect();
        format!(",\"subcommittees\":[{}]", items.join(","))
    });
    format!(
        "{{\"id\":{},\"name\":{},\"chamber\":{},\"title\":{},\"rank\":{},\"side\":{}{nested}}}",
        json_string(&s.id),
        json_string(&s.name),
        json_string(&s.chamber),
        opt_str(s.title.as_deref()),
        s.rank.map_or("null".into(), |v| v.to_string()),
        opt_str(s.side.as_deref())
    )
}

pub(crate) fn member_committees_json(m: &MemberCommittees) -> String {
    let items: Vec<String> = m
        .committees
        .iter()
        .map(|c: &MemberCommittee| seat(&c.seat, Some(&c.subcommittees)))
        .collect();
    format!(
        "{{\"bioguide\":{},\"as_of\":{},\"committees\":[{}],\"note\":{},\"use_limits\":{}}}",
        json_string(&m.bioguide),
        opt_str(m.as_of.as_deref()),
        items.join(","),
        json_string(COMMITTEE_NOTE),
        json_string(USE_LIMITS)
    )
}
