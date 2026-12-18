//! Platform-independent core of Runway: the data model, money handling, monthly
//! analysis, budget planning and spending suggestions. The Dioxus UI (compiled to
//! WebAssembly) and the Tauri shell both depend on this crate.

pub mod accounts;
pub mod analysis;
pub mod budget;
pub mod goals;
pub mod insights;
pub mod model;
pub mod money;
pub mod month;
pub mod persist;
pub mod sample;

pub use accounts::{CardStatus, HEALTHY_UTILIZATION, SavingsStatus, card_statuses, savings_statuses};
pub use analysis::{CategorySpend, MonthSummary, MonthTiming, MonthTotal, Pace, month_totals};
pub use goals::{GoalState, GoalStatus, goal_statuses, monthly_need};
pub use budget::{Split, split_income, suggest_budgets};
pub use insights::{
    Insight, InsightAction, Severity, generate as generate_insights, pace_sentence,
};
pub use model::*;
pub use money::{AmountError, Currency, PESO, cents_to_input, parse_amount};
pub use month::YearMonth;
pub use sample::sample_data;
