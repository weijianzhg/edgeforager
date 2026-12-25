//! Deterministic market calculations and research on public historical evidence.
//! Agent output can propose a bounded rule. It cannot supply prices or orders.
#[cfg(analyst_host)]
pub(crate) mod history;
#[cfg(analyst_host)]
mod knowledge;
mod market;
mod panel;
#[cfg(analyst_host)]
mod register;
mod replay;
#[cfg(analyst_host)]
mod study;
pub(crate) mod validation;

#[cfg(analyst_host)]
pub use market::{alpha, fit, snapshot};
pub use panel::{ScorePanel, score_panel};
pub use replay::{BacktestArgs, backtest};
#[cfg(analyst_host)]
pub use study::{ResearchArgs, SwarmArgs, research, swarm};

#[cfg(analyst_host)]
pub(crate) use market::Quote;
pub(crate) use market::relative_move;
