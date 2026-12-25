//! Loads parsed ownership filings into the PostgreSQL point-in-time ledger
//! (`migrations/`).
//!
//! * [`rows`]: filing XML + sidecar → table rows. Pure, tested offline.
//! * [`amend`]: may an amendment's rows replace the report it amends? Pure,
//!   tested offline (ADR 0005).
//! * `sha256_hex` (from `oe-core`): fingerprint of each raw filing.
//! * [`db`]: connect, migrate, load in batches, link amendments, status.
//!   Needs a PostgreSQL server.
//!
//! This is the only crate in the workspace that depends on a database driver,
//! which keeps the core crates dependency-free (ADR 0001, ADR 0004).

pub mod amend;
pub mod as_of;
pub mod changes;
pub mod company;
pub mod company_context;
pub mod db;
pub mod delisting;
pub mod distress_inputs;
pub mod events;
pub mod f13;
pub mod f13_events;
pub mod f13_moves;
pub mod filing_view;
pub mod form_d;
pub mod forward;
pub mod gate3;
pub mod holders;
pub mod house;
pub mod house_rankings;
pub mod lab;
pub mod lab_recommend;
pub mod leadership;
pub mod market_trades;
pub mod matching;
pub mod members;
pub mod mentions;
pub mod model_distress;
pub mod model_features;
pub mod model_notice;
pub mod model_sequences;
pub mod models;
pub mod network;
pub mod notices;
pub mod nport;
pub mod npx;
pub mod officials;
pub mod other;
pub mod people;
pub mod prices;
pub mod profile;
pub mod quality;
pub mod registry;
pub mod relationships;
pub mod review;
pub mod rows;
pub mod sc13d_text;
pub mod shares;
pub mod sources;
pub mod stamp;
pub mod study;
pub mod study_read;
pub mod washington;
pub mod watch_new;

pub use amend::{compare, RowShape, Verdict};
pub use as_of::{
    company_as_of, compare_stakes, eastern_cutoff_utc, AsOfRow, CompanyAsOf, Comparison,
    Correction as AsOfCorrection, HeldBack, HoldingChange, HoldingPoint, StakeChange,
    StakeComparison, StakeFiling, StakePerson, StakePoint, SCHEDULE13_XML_START,
};
pub use changes::{
    changes_from_rows, company_changes, company_changes_with, family_roots, group_families, Mover,
    QuarterChange, TOP_MOVERS,
};
pub use company::{
    company, find_companies, find_companies_by_former_name, former_names, issuers_for_aliases,
    replace_fund_trusts, replace_issuer_aliases, replace_issuer_directory, replace_sec_companies,
    trade_marks, Company, CompanyInsider, CompanyTrade, DirectoryCounts, FormerNameRow, TradeMark,
    TradesOf,
};
pub use company_context::{
    company_context, eight_k_item_name, status_badge, status_kind, AnnualPoint, CompanyContext,
    ContestRow, EightK, EightKItem, FinItem, FinMetric, Financials, Form144Row, Industry, Peer,
    PlanRow, SharesFact, StatusBadge, StatusEvent,
};
pub use db::{
    check_schema, connect, flow_by_day, link_amendments, link_pass, load_batch, load_batch_with,
    maintain, migrate, status, trade_history, waiting_amendments, FlowDay, HistoryTrade,
    LinkReport, LoadReport, MaintainReport, Status, StoreError, MIGRATIONS,
};
pub use delisting::{
    delisting_count, load_delistings, DelistingRow, DELISTING_8K_ITEMS, DELISTING_FORMS,
};
pub use distress_inputs::{
    filing_item_rows, keep_financial_fact, load_filing_items, load_financial_facts, log_bulk_load,
    FilingItemRow,
};
pub use events::{
    event_counts, latest_tickers, ledger_purchases, query_events, replace_event_feed, EventFilter,
    EventPage, EventRow, LedgerPurchase, PurchasesLeftOut,
};
pub use f13::{
    company_holders, f13_periods, issuer_name_index, latest_complete_period, link_holdings,
    link_holdings_checked, load_data_set, load_other_managers, loaded_other_manager_sets,
    manager_holdings, mark_other_manager_set, rebuild_positions, rebuild_positions_for,
    relink_data_set, CompanyHolders, F13BuildReport, F13LoadReport, F13RelinkReport, HolderQuarter,
    HolderRow, IssuerIndex, ManagerHoldings, Outstanding, PositionRow,
};
pub use f13_events::{
    directory_names, f13_cached_periods, f13_load_cached_events, f13_period_fingerprints,
    f13_position_changes, f13_store_cached_events, f13_unusable, F13CachedEvent, F13ChangeRow,
    F13EventScope, F13Holding, F13PeriodFingerprint,
};
pub use f13_moves::{
    add_tickers, build_moves, class_signature, company_moves, compare_csv, compare_lines,
    manager_compare, manager_list, move_periods, position_moves, security_group, select_rows,
    split_factor, CompanyMove, CompareProblem, CompareRow, CompareSort, CompareView, ManagerList,
    ManagerListRow, ManagerQuarter, ManagerSort, MoveFilter, MoveKind, MovePeriod, MovesPage,
    MovesReport, PositionMove, QuarterCompare, QuarterLine,
};
pub use filing_view::{
    compare_versions, filing_view, is_accession, AmendmentComparison, AmendmentRef, EventRef,
    FilingLine, FilingOwner, FilingView, RowChange, Section, VersionRef,
};
pub use form_d::{
    company_private_raises, investor_form_d, load_data_set as load_form_d_data_set,
    FormDLoadReport, FormDRole, InvestorFormD, PrivateOffering, PrivateRaises, RelatedPersonOut,
    YearTotal,
};
pub use forward::{
    append_forward_predictions, filing_days, filing_items_through, forward_log, NewPrediction,
    StoredPrediction,
};
pub use gate3::{gate3_coverage, gate3_sample, Gate3Coverage, Gate3Line};
pub use holders::{
    holder_view, join_holders, resolve_insider_holdings, HolderLine, HolderSource, HolderView,
    InsiderBalanceRow, RawHolder, ResolvedHolding,
};
pub use house::{
    house_reports_to_read, member_activity, member_activity_for, official_trades,
    replace_house_transactions, HouseLoadReport, HouseRead, HouseTxRow, MemberActivity,
    OfficialTrade, OfficialTradeFilter,
};
pub use house_rankings::{
    build_ranking, company_cik, house_committee_choices, house_ranking, member_committees,
    nest_seats, sec_ticker_index, CommitteeChoice, CommitteeChoices, CompanyRank, LeftOut,
    MemberCommittee, MemberCommittees, RankMember, RankOrder, RankSide, Ranking, RankingFilter,
    Seat, SectorRank, SideFigures, MAX_RANK_LIMIT,
};
pub use leadership::{item_words, leadership_changes, LeadershipChange};
pub use market_trades::{
    csv_cell, insider_trades, insider_trades_csv, is_ceo_title, is_cfo_title, pct_change,
    role_groups, InsiderTrade, InsiderTradeFilter, InsiderTradePage, RoleGroup, Side as TradeSide,
    Sort as TradeSort, TradeOwner, DEFAULT_DAYS as INSIDER_TRADES_DEFAULT_DAYS,
    MAX_CSV_ROWS as INSIDER_CSV_MAX_ROWS, MAX_PAGE as INSIDER_PAGE_MAX,
};
pub use matching::{match_page, CompanyMatch, PageMatches, MAX_CANDIDATES};
pub use members::{
    family_view, load_member_parts, member_sets, FamilyPart, FamilyView, IncludedManager,
};
pub use model_distress::{
    build_distress_samples, extract_distress_dataset, DistressDataset, DistressDiagnostics,
    DistressInputs,
};
pub use model_features::{
    extract_frozen_model_dataset, extract_frozen_model_dataset_since, extract_round2_dataset,
    find_frozen_model, FrozenCase, FrozenDataset, FrozenModelDef, Round2Dataset, Round2Row,
    Round2Target, FROZEN_MODELS,
};
pub use model_notice::{
    build_notice_samples, extract_notice_dataset, NoticeDataset, RawNotice, SellerRows,
};
pub use models::{
    build_track1_samples, extract_track1_dataset, extract_track2_dataset, find_model,
    latest_model_runs, load_model_dataset, local_scores_for_issuer, lockbox_opened_by,
    model_method_spec, model_run_detail, record_frozen_lockbox_run, run_model, ModelDataset,
    ModelDef, ModelSource, RawInsiderEvent, RunDiagnostics, StoredModelRun, StoredModelScore,
    TimedInvestorLink, Track1Dataset, MODELS, MODEL_METHOD, MODEL_METHOD_SPEC, MODEL_METHOD_V2,
    MODEL_METHOD_V2_SPEC, MODEL_METHOD_V3, MODEL_METHOD_V3_SPEC, MODEL_METHOD_V4,
    MODEL_METHOD_V4_SPEC,
};
pub use network::{
    board_interlocks, interlock_leaders, neighbourhood, Center, Interlock, Interlocks,
    LeaderCompany, LeaderCompanyRow, LeaderPerson, Leaders, Limits, NetEdge, NetNode, Network,
    SharedRole,
};
pub use notices::{investor_notices, Form144Class, Form144Item, InvestorNotices, PlanItem};
pub use nport::{
    company_funds, find_funds, fund_series, link_fund_holdings, load_nport_set, nport_sets,
    rebuild_nport_current, ticker_index, CompanyFunds, FundRow, FundSeries, NportLoadReport,
    SeriesHolding,
};
pub use npx::{
    clear_npx, company_votes, count_securities, filer_votes, link_securities, load_npx_filings,
    matter_votes, npx_coverage, npx_loaded, rebuild_npx, CompanyVotes, FilerVotes, MatterVotes,
    NpxLinks, NpxLoadReport, SeasonCoverage, SecurityNames, VotesOf,
};
pub use oe_core::sha256_hex;
pub use officials::{
    find_officials, load_house_reports, load_members, official_by_id, HouseReportRow,
    HouseReportsReport, MembersReport, OfficialSummary,
};
pub use other::{
    adoption_history, contest_history, form144_history, ledger_contests, ledger_form144,
    ledger_original_13ds, load_other, prepare_other, schedule13g_history, ContestHeader, OtherDoc,
    OtherFiling, OtherReport, Stored13G, StoredAdoption, StoredContest, StoredNotice,
};
pub use people::{
    build_people_index, lookup, lookup_by_id, ContestFiling, FundSummary, Holding, InsiderRole,
    Lookup, PeopleIndexReport, PersonCard, Receipt, RelationshipSummary, Trade, MAX_LINKED_KEYS,
};
pub use prices::{
    build_outcomes, check_series, import_prices, import_prices_with_raw, insider_records,
    outcome_summary, outcomes, outcomes_up_to_date, price_status, prices_for, segment_price_ratios,
    wanted_symbols, CheckReport, HorizonStats, ImportReport, InsiderRecord, OutcomeReport,
    OutcomeRow, OutcomeSummary, OutcomesOf, PriceAdjustmentSegment, PriceSeries, PriceStatus,
    BENCHMARK, HORIZONS,
};
pub use profile::{
    issuers_needing_sic, manager_profile, profile_from_rows, sic_division, store_issuer_sic,
    Change, IndustryShare, LongHeld, ManagerProfile, PosRow, QuarterStat, SectorShare,
};
pub use quality::{
    check_build_drift, draw_gold_sample, pair_key, parse_gold, score_gold, score_gold_db,
    DriftWarning, GoldEntry, GoldVerdict, PairState, QualityReport, RulePrecision, SamplePair,
    SuggestionStats, WrongLink, DRIFT_MAX_FACTOR, DRIFT_MIN_BASE,
};
pub use registry::{
    assemble as assemble_registry, build_registry, build_registry_checked, evaluate_corrections,
    identity_key_for_alert, investor_ciks, investor_view, name_key, parse_correction_lines,
    parse_corrections, resolve_identities, resolve_investor, split_pairs,
    suggest_official_insiders, valid_proof, Correction, CorrectionLine, InvestorView,
    RecordedCorrection, RegistryReport,
};
pub use relationships::{build_relationships, RelationshipReport};
pub use review::{
    describe_identity, review_queue, ReviewCandidate, ReviewDecision, ReviewEntry, ReviewPage,
    MAX_PAGE as REVIEW_PAGE,
};
pub use rows::{
    prepare, prepare_bulk, FilingRow, HoldingRow, OwnerRole, PrepareError, Prepared, Sidecar,
    TransactionDetailRow, TransactionRow,
};
pub use shares::{
    build_issuer_shares, companyfacts_loaded_ciks, missing_share_counts, periods_for_shares,
    replace_shares_frame, shares_frame_loaded, store_companyfacts_shares, store_cover_counts,
    CoverCount, COVER_CONCEPT, SHARES_CONCEPTS,
};
pub use sources::{
    data_health, freshness, outdated, BuildHealth, DataHealth, Freshness, SourceHealth,
};
pub use study::{
    compute_figures, compute_figures_at, compute_sensitivity, find_study, load_yardstick,
    run_study, run_study_with, run_study_with_yardstick, scenario_inputs, verify_study, CaseInput,
    CaseRecord, CaseStatus, Counts, Figure, FigureKind, Range, StudyDef, StudyRun, Verification,
    Yardstick, MAX_CLUSTER_SHARE, METHOD, METHOD_V2, METHOD_V3, METHOD_V4, SCENARIOS, STUDIES,
};
pub use study_read::{all_cases, latest_run, study_cases, CasePage, CaseRow};
pub use washington::{
    company_washington, contract_run_age_days, drop_unlinked_recipients, fiscal_year_of,
    lda_resume_day, link_clients, link_recipient_names, link_recipients, load_reports,
    log_contract_run, log_sweep, name_book, name_link, parse_recipient_review, recipient_review,
    replace_recipient, strict_name, summarize_lobbying, Basis, ContractRecipient, ContractRun,
    Contracts, CurrentReport, Firm, FiscalYear, IssueCount, LdaLoadReport, LinkCounts,
    LinkedRecipient, LoadedPeriod, Lobbying, NameBook, NameLink, QuarterFigure, RecipientFigures,
    RecipientLinks, RecipientReview, Sweep, Washington,
};
pub use watch_new::{
    watch_news, NewFiling, NewHouseTrade, NewNotice, NewTrade, NewestLoaded, Pin, PinId, PinNews,
    WatchNews, MAX_PINS, MAX_ROWS,
};

/// The database connection type, re-exported so callers need no driver dependency.
pub use postgres::Client;
