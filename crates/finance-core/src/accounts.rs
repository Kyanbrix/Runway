//! Credit card and savings account balances.
//!
//! Card purchases are ordinary expenses with `account = Some(card)`; payments are
//! `CardPayment` transactions. A card's balance is what was owed when it was added
//! plus purchases minus payments dated from then on.
//!
//! What's *due* on a due date is the balance at the statement close before it,
//! less payments made since that close. Cards without a known statement day are
//! assumed to close three weeks before the due date, which is typical.

use chrono::{Duration, NaiveDate};

use crate::model::{AppData, CreditCard, SavingsAccount, TxKind};
use crate::month::YearMonth;

/// Typical gap between a statement closing and its payment being due.
const DEFAULT_GRACE_DAYS: i64 = 21;
/// Utilization above this share starts to hurt credit scores.
pub const HEALTHY_UTILIZATION: f64 = 0.30;

#[derive(Debug, Clone, PartialEq)]
pub struct CardStatus {
    pub card_id: u64,
    pub name: String,
    pub limit: i64,
    /// Owed right now.
    pub balance: i64,
    pub available: i64,
    /// Balance as a share of the limit.
    pub utilization: f64,
    pub next_due: NaiveDate,
    pub days_until_due: i64,
    /// Still to pay by `next_due` to clear the statement. While the statement
    /// is still open this is a running total that grows with new purchases.
    pub amount_due: i64,
    /// When the statement for `next_due` closes.
    pub statement_close: NaiveDate,
    /// The statement for `next_due` hasn't closed yet.
    pub statement_open: bool,
    /// A due date that has passed without the statement being paid in full.
    pub overdue: Option<(NaiveDate, i64)>,
    /// Rough interest for a month if the current balance is carried.
    pub monthly_interest: i64,
    /// Purchases on this card in the month being viewed.
    pub month_purchases: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SavingsStatus {
    pub account_id: u64,
    pub name: String,
    pub balance: i64,
    pub deposited: i64,
    pub withdrawn: i64,
}

fn due_on_or_after(card: &CreditCard, date: NaiveDate) -> NaiveDate {
    let ym = YearMonth::of(date);
    let due = ym.day(card.due_day as u32);
    if due >= date { due } else { ym.next().day(card.due_day as u32) }
}

fn due_before(card: &CreditCard, date: NaiveDate) -> NaiveDate {
    let ym = YearMonth::of(date);
    let due = ym.day(card.due_day as u32);
    if due < date { due } else { ym.prev().day(card.due_day as u32) }
}

/// The statement close that a due date pays off.
pub fn statement_close(card: &CreditCard, due: NaiveDate) -> NaiveDate {
    match card.statement_day {
        Some(day) => {
            let ym = YearMonth::of(due);
            let close = ym.day(day as u32);
            if close < due { close } else { ym.prev().day(day as u32) }
        }
        None => due - Duration::days(DEFAULT_GRACE_DAYS),
    }
}

fn counts(card: &CreditCard, date: NaiveDate) -> bool {
    date >= card.opening_date
}

/// Purchases and payments on a card from its opening date, filtered by date.
fn sums(data: &AppData, card: &CreditCard, include: impl Fn(NaiveDate) -> bool) -> (i64, i64) {
    data.transactions
        .iter()
        .filter(|t| t.account == Some(card.id) && counts(card, t.date) && include(t.date))
        .fold((0, 0), |(charges, payments), t| match t.kind {
            TxKind::Expense => (charges + t.amount, payments),
            TxKind::CardPayment => (charges, payments + t.amount),
            _ => (charges, payments),
        })
}

/// What was owed at the end of `date`.
pub fn balance_on(data: &AppData, card: &CreditCard, date: NaiveDate) -> i64 {
    if date < card.opening_date {
        return 0;
    }
    let (charges, payments) = sums(data, card, |d| d <= date);
    card.opening_balance + charges - payments
}

/// What has to be paid by `due` to clear the statement it belongs to.
pub fn amount_due(data: &AppData, card: &CreditCard, due: NaiveDate) -> i64 {
    let close = statement_close(card, due);
    if close < card.opening_date {
        // The card was added mid-cycle: treat the opening balance as this statement.
        let (_, paid) = sums(data, card, |d| d <= due);
        return (card.opening_balance - paid).max(0);
    }
    let (_, paid_since) = sums(data, card, |d| d > close && d <= due);
    (balance_on(data, card, close) - paid_since).max(0)
}

pub fn card_status(data: &AppData, card: &CreditCard, today: NaiveDate, month: YearMonth) -> CardStatus {
    let balance = balance_on(data, card, today).max(0);
    let next_due = due_on_or_after(card, today);
    let prev_due = due_before(card, today);
    let overdue = if prev_due >= card.opening_date {
        let unpaid = amount_due(data, card, prev_due);
        // Payments made after the due date still count toward clearing it.
        let (_, late_paid) = sums(data, card, |d| d > prev_due && d <= today);
        let still = unpaid - late_paid;
        (still > 0).then_some((prev_due, still))
    } else {
        None
    };
    let month_purchases = data
        .transactions
        .iter()
        .filter(|t| t.kind == TxKind::Expense && t.account == Some(card.id) && month.contains(t.date))
        .map(|t| t.amount)
        .sum();
    CardStatus {
        card_id: card.id,
        name: card.name.clone(),
        limit: card.limit,
        balance,
        available: (card.limit - balance).max(0),
        utilization: if card.limit > 0 { balance as f64 / card.limit as f64 } else { 0.0 },
        next_due,
        days_until_due: (next_due - today).num_days(),
        amount_due: amount_due(data, card, next_due).min(balance),
        statement_close: statement_close(card, next_due),
        statement_open: statement_close(card, next_due) > today,
        overdue,
        monthly_interest: balance * card.apr_bps as i64 / 10_000 / 12,
        month_purchases,
    }
}

pub fn card_statuses(data: &AppData, today: NaiveDate, month: YearMonth) -> Vec<CardStatus> {
    data.cards.iter().map(|c| card_status(data, c, today, month)).collect()
}

pub fn savings_status(data: &AppData, account: &SavingsAccount, month: YearMonth) -> SavingsStatus {
    let (mut balance, mut deposited, mut withdrawn) = (account.opening_balance, 0, 0);
    for t in data.transactions.iter().filter(|t| t.account == Some(account.id)) {
        match t.kind {
            TxKind::SavingsDeposit => {
                balance += t.amount;
                if month.contains(t.date) {
                    deposited += t.amount;
                }
            }
            TxKind::SavingsWithdrawal => {
                balance -= t.amount;
                if month.contains(t.date) {
                    withdrawn += t.amount;
                }
            }
            _ => {}
        }
    }
    SavingsStatus {
        account_id: account.id,
        name: account.name.clone(),
        balance,
        deposited,
        withdrawn,
    }
}

pub fn savings_statuses(data: &AppData, month: YearMonth) -> Vec<SavingsStatus> {
    data.savings.iter().map(|a| savings_status(data, a, month)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{CardInput, TxInput};

    fn d(m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, m, day).unwrap()
    }

    /// Statement closes on the 25th, payment due on the 15th of the next month.
    fn setup(opening_balance: i64) -> (AppData, u64) {
        let mut data = AppData::default();
        let id = data
            .add_card(CardInput {
                name: "Visa".into(),
                limit: 5_000_000,
                due_day: 15,
                statement_day: Some(25),
                apr_bps: 2400,
                opening_balance,
                opening_date: d(10, 1),
            })
            .unwrap();
        (data, id)
    }

    fn tx(data: &mut AppData, kind: TxKind, card: u64, date: NaiveDate, amount: i64) {
        data.add_transaction(TxInput {
            kind,
            amount,
            category_id: 2,
            date,
            note: String::new(),
            account: Some(card),
            goal: None,
        })
            .unwrap();
    }

    #[test]
    fn due_dates_roll_forward() {
        let (data, id) = setup(0);
        let card = data.card(id).unwrap();
        assert_eq!(due_on_or_after(card, d(12, 15)), d(12, 15));
        assert_eq!(due_on_or_after(card, d(12, 16)), NaiveDate::from_ymd_opt(2027, 1, 15).unwrap());
        assert_eq!(due_before(card, d(12, 15)), d(11, 15));
        assert_eq!(statement_close(card, d(12, 15)), d(11, 25));
    }

    #[test]
    fn statement_amount_excludes_new_purchases() {
        let (mut data, id) = setup(0);
        tx(&mut data, TxKind::Expense, id, d(11, 20), 100_000); // on the Nov 25 statement
        tx(&mut data, TxKind::Expense, id, d(11, 28), 40_000); // next statement
        let card = data.card(id).unwrap().clone();
        let s = card_status(&data, &card, d(12, 1), YearMonth::new(2026, 12));
        assert_eq!(s.balance, 140_000);
        assert_eq!(s.next_due, d(12, 15));
        assert_eq!(s.amount_due, 100_000);
        assert_eq!(s.days_until_due, 14);
        assert_eq!(s.overdue, None);
        assert_eq!(s.monthly_interest, 140_000 * 2400 / 10_000 / 12);
    }

    #[test]
    fn payments_reduce_due_and_balance() {
        let (mut data, id) = setup(0);
        tx(&mut data, TxKind::Expense, id, d(11, 20), 100_000);
        tx(&mut data, TxKind::CardPayment, id, d(12, 2), 60_000);
        let card = data.card(id).unwrap().clone();
        let s = card_status(&data, &card, d(12, 3), YearMonth::new(2026, 12));
        assert_eq!(s.amount_due, 40_000);
        assert_eq!(s.balance, 40_000);
    }

    #[test]
    fn missed_payment_is_overdue_until_paid() {
        let (mut data, id) = setup(0);
        tx(&mut data, TxKind::Expense, id, d(10, 20), 100_000); // due Nov 15
        let card = data.card(id).unwrap().clone();
        let late = card_status(&data, &card, d(11, 20), YearMonth::new(2026, 11));
        assert_eq!(late.overdue, Some((d(11, 15), 100_000)));
        tx(&mut data, TxKind::CardPayment, id, d(11, 21), 100_000);
        let paid = card_status(&data, &card, d(11, 22), YearMonth::new(2026, 11));
        assert_eq!(paid.overdue, None);
    }

    #[test]
    fn opening_balance_is_due_first() {
        let (data, id) = setup(250_000);
        let card = data.card(id).unwrap().clone();
        // First due date after opening (Oct 1) is Oct 15; its close (Sep 25) predates opening.
        let s = card_status(&data, &card, d(10, 5), YearMonth::new(2026, 10));
        assert_eq!(s.balance, 250_000);
        assert_eq!(s.amount_due, 250_000);
        assert!((s.utilization - 0.05).abs() < 1e-9);
    }

    #[test]
    fn purchases_before_opening_are_ignored() {
        let (mut data, id) = setup(0);
        tx(&mut data, TxKind::Expense, id, d(9, 20), 99_000);
        let card = data.card(id).unwrap().clone();
        assert_eq!(balance_on(&data, &card, d(12, 1)), 0);
    }

    #[test]
    fn card_without_statement_day_assumes_three_weeks() {
        let (mut data, id) = setup(0);
        data.cards[0].statement_day = None;
        let card = data.card(id).unwrap().clone();
        assert_eq!(statement_close(&card, d(12, 15)), d(11, 24));
    }

    #[test]
    fn savings_balance_and_month_moves() {
        let mut data = AppData::default();
        let id = data.add_savings("Emergency fund", 100_000).unwrap();
        for (kind, date, amount) in [
            (TxKind::SavingsDeposit, d(11, 30), 50_000),
            (TxKind::SavingsDeposit, d(12, 1), 50_000),
            (TxKind::SavingsWithdrawal, d(12, 3), 20_000),
        ] {
            data.add_transaction(TxInput {
                kind,
                amount,
                category_id: 0,
                date,
                note: String::new(),
                account: Some(id),
                goal: None,
            })
            .unwrap();
        }
        let s = savings_status(&data, data.savings_account(id).unwrap(), YearMonth::new(2026, 12));
        assert_eq!(s.balance, 180_000);
        assert_eq!(s.deposited, 50_000);
        assert_eq!(s.withdrawn, 20_000);
    }
}
