#![cfg_attr(test, allow(clippy::field_reassign_with_default))]
//! The Strategy Lab engine (ADR 0018, `lab/method.v1.md`).
//!
//! Pure and std-only: strategies are JSON documents in a small closed
//! grammar, backtests are daily portfolio simulations over prices handed in
//! by the caller, and every comparison (SPY, placebo, bootstrap, deflated
//! Sharpe) is computed here with seeded randomness. Nothing in this crate
//! reads a database or the network.

pub mod backtest;
pub mod data;
pub mod report;
pub mod sim;
pub mod stats;
pub mod strategy;

pub use backtest::{
    backtest, candidates, Backtest, BacktestParams, Candidate, CandidateCounts, TrialStats,
};
pub use data::{BandPool, Inputs, PriceSeries, SignalRow, SizeBand, Val};
pub use report::{evidence_tier, passes_holdout, result_json, Evidence, Forward, Tier};
pub use sim::{Counts, SimResult, Window};
pub use strategy::{Strategy, StrategyError};
