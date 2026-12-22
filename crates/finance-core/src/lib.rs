//! Platform-independent core of Runway: the data model, money handling, monthly
//! analysis, budget planning and spending suggestions. The Dioxus UI (compiled to
//! WebAssembly) and the Tauri shell both depend on this crate.

pub mod accounts;
pub mod ai;
pub mod wallet;
pub mod year;
pub mod analysis;
pub mod auth;
pub mod budget;
pub mod card_design;
pub mod debit;
pub mod fx;
pub mod goals;
pub mod import;
pub mod insights;
pub mod installments;
pub mod balances;
pub mod deposit;
pub mod loans;
pub mod model;
pub mod money;
pub mod moves;
pub mod month;
pub mod persist;
pub mod salary;
pub mod sample;
pub mod screenshots;
pub mod send;
pub mod statement;
pub mod stocks;
pub mod subscriptions;
pub mod sync;
pub mod today;

pub use accounts::{
    Bill, BillStatus, CardStatus, HEALTHY_UTILIZATION, SavingsStatus, bill_waiting_on, bill_waiting_when_added, card_bills,
    card_statuses, savings_statuses,
};
pub use analysis::{CategorySpend, MonthSummary, MonthTiming, MonthTotal, Pace, month_totals};
pub use installments::{Installment, InstallmentInput, InstallmentPart, UpcomingPortion};
pub use statement::{BalanceCheck, Statement};
pub use stocks::{Quote, StockCache};
pub use subscriptions::{Subscription, SubscriptionInput, UpcomingCharge};
pub use ai::{ChatMessage, ChatRole};
pub use debit::{DebitAccount, DebitInput, DebitStatus, debit_statuses};
pub use goals::{GoalState, GoalStatus, goal_statuses, monthly_need};
pub use budget::IncomePlan;
pub use card_design::{CardDesign, card_design};
pub use insights::{
    Insight, InsightAction, Severity, generate as generate_insights,
};
pub use import::{Choice, Found, ImportRow};
pub use model::*;
pub use moves::{MoveInput, Withdrawal};
pub use debit::AccountKind;
pub use money::{AmountError, Currency, PESO, cents_to_input, parse_amount};
pub use month::YearMonth;
pub use deposit::{AtBank, DepositInput};
pub use loans::{Loan, LoanInput, LoanStatus, loan_statuses};
pub use salary::{ExpectedSalary, SalaryReceipt};
pub use sample::sample_data;
pub use send::{recent_recipients, send_category};
pub use today::{AccountToUse, CardToUse, CardUse, LimitedBy, SpendToday};
pub use year::{YearCategory, YearSpend, first_year, year_purchases, year_spending};
