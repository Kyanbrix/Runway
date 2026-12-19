//! Platform-independent core of Runway: the data model, money handling, monthly
//! analysis, budget planning and spending suggestions. The Dioxus UI (compiled to
//! WebAssembly) and the Tauri shell both depend on this crate.

pub mod accounts;
pub mod ai;
pub mod wallet;
pub mod analysis;
pub mod auth;
pub mod budget;
pub mod debit;
pub mod goals;
pub mod insights;
pub mod model;
pub mod money;
pub mod month;
pub mod persist;
pub mod sample;
pub mod subscriptions;
pub mod sync;

pub use accounts::{
    Bill, BillStatus, CardStatus, HEALTHY_UTILIZATION, SavingsStatus, bill_waiting_on, bill_waiting_when_added, card_bills,
    card_statuses, savings_statuses,
};
pub use analysis::{CategorySpend, MonthSummary, MonthTiming, MonthTotal, Pace, month_totals};
pub use subscriptions::{Subscription, SubscriptionInput, UpcomingCharge};
pub use ai::{ChatMessage, ChatRole};
pub use debit::{DebitAccount, DebitInput, DebitStatus, debit_statuses};
pub use goals::{GoalState, GoalStatus, goal_statuses, monthly_need};
pub use budget::{Split, split_income, suggest_budgets};
pub use insights::{
    Insight, InsightAction, Severity, generate as generate_insights, pace_sentence,
};
pub use model::*;
pub use money::{AmountError, Currency, PESO, cents_to_input, parse_amount};
pub use month::YearMonth;
pub use sample::sample_data;
