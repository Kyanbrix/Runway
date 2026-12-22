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

use crate::model::{AppData, CreditCard, SavingsAccount, Transaction, TxKind};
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
    /// Installment portions not billed yet. They aren't owed now but still
    /// use up the credit limit.
    pub on_installment: i64,
    /// See [`CreditCard::pay_later`].
    pub pay_later: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SavingsStatus {
    pub account_id: u64,
    pub name: String,
    pub balance: i64,
    pub deposited: i64,
    pub withdrawn: i64,
    /// See [`SavingsAccount::security_deposit`].
    pub security_deposit: bool,
}

fn due_on_or_after(card: &CreditCard, date: NaiveDate) -> NaiveDate {
    let ym = YearMonth::of(date);
    let due = ym.day(card.due_day as u32);
    if due >= date { due } else { ym.next().day(card.due_day as u32) }
}

/// The due date of the first bill whose statement closes on or after `date`:
/// the bill a purchase made on `date` lands on.
pub fn first_bill_due(card: &CreditCard, date: NaiveDate) -> NaiveDate {
    let mut due = due_on_or_after(card, date);
    while statement_close(card, due) < date {
        due = due_on_or_after(card, due + Duration::days(1));
    }
    due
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

/// If the card was added after a billing date but before that bill was due,
/// returns that bill's (billing date, due date).
pub fn bill_waiting_when_added(card: &CreditCard) -> Option<(NaiveDate, NaiveDate)> {
    let due = due_on_or_after(card, card.opening_date);
    let close = statement_close(card, due);
    (close < card.opening_date).then_some((close, due))
}

/// The same check for a card that's still being filled in.
pub fn bill_waiting_on(due_day: u8, statement_day: Option<u8>, added: NaiveDate) -> Option<(NaiveDate, NaiveDate)> {
    let card = CreditCard {
        pay_later: false,
        color_slot: None,
        plain_card: false,
        id: 0,
        name: String::new(),
        limit: 0,
        due_day: due_day.clamp(1, 31),
        statement_day: statement_day.map(|d| d.clamp(1, 31)),
        apr_bps: 0,
        opening_balance: 0,
        opening_date: added,
        opening_billed: None,
        opening_from_id: 0,
    };
    bill_waiting_when_added(&card)
}

/// The part of the opening balance that was on the bill already out when the
/// card was added (see [`bill_waiting_when_added`]).
fn opening_on_bill(card: &CreditCard) -> i64 {
    let owed = card.opening_balance.max(0);
    card.opening_billed.unwrap_or(owed).clamp(0, owed)
}

/// Whether a transaction came after what's owed was last set. A statement's
/// rows from that same day are in it already, like on a debit card.
fn counts(data: &AppData, card: &CreditCard, t: &Transaction) -> bool {
    (t.date > card.opening_date
        || (t.date == card.opening_date && t.id >= card.opening_from_id && t.bank_ref.is_none()))
        && (t.kind != TxKind::Expense || data.adds_to_owed(t))
}

/// Purchases and payments that change what's owed, from the day it was set,
/// filtered by date.
fn sums(data: &AppData, card: &CreditCard, include: impl Fn(NaiveDate) -> bool) -> (i64, i64) {
    data.transactions
        .iter()
        .filter(|t| t.account == Some(card.id) && counts(data, card, t) && include(t.date))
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
        // The card was added after this bill went out: only the part of the
        // opening balance that was on it is due now.
        let (_, paid) = sums(data, card, |d| d <= due);
        return (opening_on_bill(card) - paid).max(0);
    }
    let (_, paid_since) = sums(data, card, |d| d > close && d <= due);
    (balance_on(data, card, close) - paid_since).max(0)
}

pub fn card_status(data: &AppData, card: &CreditCard, today: NaiveDate, month: YearMonth) -> CardStatus {
    let balance = balance_on(data, card, today).max(0);
    let mut next_due = due_on_or_after(card, today);
    // A bill that's out and already paid in full is done: look at the next one.
    if statement_close(card, next_due) <= today && amount_due(data, card, next_due).min(balance) == 0 {
        next_due = due_on_or_after(card, next_due + Duration::days(1));
    }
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
    let on_installment: i64 = data.installments.iter().filter(|p| p.card == card.id).map(|p| p.left()).sum();
    let used = balance + on_installment;
    CardStatus {
        pay_later: card.pay_later,
        card_id: card.id,
        name: card.name.clone(),
        limit: card.limit,
        balance,
        available: (card.limit - used).max(0),
        utilization: if card.limit > 0 { used as f64 / card.limit as f64 } else { 0.0 },
        next_due,
        days_until_due: (next_due - today).num_days(),
        amount_due: amount_due(data, card, next_due).min(balance),
        statement_close: statement_close(card, next_due),
        statement_open: statement_close(card, next_due) > today,
        overdue,
        monthly_interest: balance * card.apr_bps as i64 / 10_000 / 12,
        month_purchases,
        on_installment,
    }
}

pub fn card_statuses(data: &AppData, today: NaiveDate, month: YearMonth) -> Vec<CardStatus> {
    data.cards.iter().map(|c| card_status(data, c, today, month)).collect()
}

/// How many bills `card_bills` returns at most, newest first.
const MAX_BILLS: usize = 12;

/// Where one bill stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BillStatus {
    /// Not billed yet: still collecting purchases until the billing date.
    Open,
    /// Billed, the due date hasn't passed, and something is still left to pay.
    Unpaid,
    /// Paid in full by the due date (or nothing was owed).
    Paid,
    /// The due date passed and part of the bill is still unpaid.
    Overdue,
    /// Fully paid, but only after the due date.
    PaidLate,
}

impl BillStatus {
    pub fn label(self) -> &'static str {
        match self {
            BillStatus::Open => "Not billed yet",
            BillStatus::Unpaid => "To pay",
            BillStatus::Paid => "Paid",
            BillStatus::Overdue => "Overdue",
            BillStatus::PaidLate => "Paid late",
        }
    }
}

/// One billing cycle of a card: what was billed on the billing (statement)
/// date and how much of it was paid by, and after, its due date.
#[derive(Debug, Clone, PartialEq)]
pub struct Bill {
    /// Last day to pay this bill without interest.
    pub due: NaiveDate,
    /// When purchases are totaled into this bill (the statement date).
    pub billing_date: NaiveDate,
    /// First day of purchases on this bill: the day after the previous billing
    /// date, never before the card's opening date. For a bill that only covers
    /// the opening balance this is the opening date, after `billing_date`.
    pub period_start: NaiveDate,
    /// Purchases made from `period_start` to `billing_date`.
    pub purchases: i64,
    pub purchase_count: usize,
    /// The statement balance on the billing date (a running total while the
    /// bill is still open). Includes anything left over from earlier bills.
    pub billed: i64,
    /// Part of `billed` paid after the billing date and by the due date.
    pub paid_on_time: i64,
    /// Part of `billed` paid after the due date.
    pub paid_late: i64,
    /// Still to pay on this bill.
    pub left: i64,
    pub status: BillStatus,
    /// The bill is the balance owed when the card was added to Runway.
    pub opening_balance: bool,
    /// Part of `billed` that was owed when the card was added (purchases made
    /// before Runway knew about the card), on the first regular bill.
    pub from_before: i64,
}

impl Bill {
    pub fn paid(&self) -> i64 {
        self.paid_on_time + self.paid_late
    }

    /// What this bill carries over from earlier bills (unpaid by its billing
    /// date). Zero when earlier bills were paid off or overpaid.
    pub fn carried_over(&self) -> i64 {
        if self.opening_balance { 0 } else { (self.billed - self.purchases - self.from_before).max(0) }
    }
}

fn bill_for(data: &AppData, card: &CreditCard, due: NaiveDate, today: NaiveDate, owed_now: i64) -> Bill {
    let billing_date = statement_close(card, due);
    let opening_balance = billing_date < card.opening_date;
    let prev_close = statement_close(card, due_before(card, due));
    let period_start = (prev_close + Duration::days(1)).max(card.opening_date);

    // The first regular bill holds whatever of the opening balance wasn't on
    // a bill that was already out when the card was added.
    let from_before = if !opening_balance && period_start == card.opening_date && prev_close < card.opening_date {
        let on_earlier = if bill_waiting_when_added(card).is_some() { opening_on_bill(card) } else { 0 };
        (card.opening_balance.max(0) - on_earlier).max(0)
    } else {
        0
    };
    let (billed, paid_window) = if opening_balance {
        let (_, paid) = sums(data, card, |d| d <= due);
        (opening_on_bill(card), paid)
    } else {
        let (_, paid) = sums(data, card, |d| d > billing_date && d <= due);
        (balance_on(data, card, billing_date).max(0), paid)
    };
    let paid_on_time = paid_window.clamp(0, billed);
    let left_at_due = billed - paid_on_time; // == amount_due(data, card, due)

    let (purchases, purchase_count) = data
        .transactions
        .iter()
        .filter(|t| {
            t.kind == TxKind::Expense
                && t.account == Some(card.id)
                && counts(data, card, t)
                && t.date >= period_start
                && t.date <= billing_date
        })
        .fold((0, 0), |(sum, n), t| (sum + t.amount, n + 1));

    let open = billing_date > today;
    let past_due = today > due;
    let paid_late = if past_due {
        // Payments after the due date go to the oldest debt first, which is this.
        let (_, late) = sums(data, card, |d| d > due && d <= today);
        late.clamp(0, left_at_due)
    } else {
        0
    };
    let left = (left_at_due - paid_late).min(owed_now).max(0);
    let status = if open {
        BillStatus::Open
    } else if !past_due {
        if left > 0 { BillStatus::Unpaid } else { BillStatus::Paid }
    } else if left_at_due == 0 {
        BillStatus::Paid
    } else if left > 0 {
        BillStatus::Overdue
    } else {
        BillStatus::PaidLate
    };

    Bill {
        due,
        billing_date,
        period_start,
        purchases,
        purchase_count,
        billed,
        paid_on_time,
        paid_late,
        left,
        status,
        opening_balance,
        from_before,
    }
}

/// A card's bills, newest first: the open cycle that is still collecting
/// purchases, the bill due next, and past bills back to the card's opening date
/// (at most twelve in all).
pub fn card_bills(data: &AppData, card: &CreditCard, today: NaiveDate) -> Vec<Bill> {
    let owed_now = balance_on(data, card, today).max(0);
    // The newest bill is the first one, due today or later, still open on `today`.
    let mut due = due_on_or_after(card, today);
    while statement_close(card, due) <= today {
        due = due_on_or_after(card, due + Duration::days(1));
    }
    let mut bills = Vec::new();
    while bills.len() < MAX_BILLS && due >= card.opening_date {
        let bill = bill_for(data, card, due, today, owed_now);
        // Skip the empty bill before a card added with nothing owed on it.
        if !(bill.opening_balance && bill.billed == 0) {
            bills.push(bill);
        }
        due = due_before(card, due);
    }
    bills
}

/// What's in a savings account: the balance last set, plus what was put in and
/// taken out since, unless balances are fixed.
pub(crate) fn savings_balance(data: &AppData, account: &SavingsAccount) -> i64 {
    if data.balances_fixed() {
        return account.opening_balance;
    }
    let since = |t: &&Transaction| match account.balance_date {
        None => true,
        Some(set) => t.date > set || (t.date == set && t.id >= account.balance_from_id && t.bank_ref.is_none()),
    };
    let moved: i64 = data
        .transactions
        .iter()
        .filter(|t| t.account == Some(account.id))
        .filter(since)
        .map(|t| match t.kind {
            TxKind::SavingsDeposit => t.amount,
            TxKind::SavingsWithdrawal => -t.amount,
            _ => 0,
        })
        .sum();
    account.opening_balance + moved
}

pub fn savings_status(data: &AppData, account: &SavingsAccount, month: YearMonth) -> SavingsStatus {
    let in_month = |kind: TxKind| -> i64 {
        data.transactions
            .iter()
            .filter(|t| t.kind == kind && t.account == Some(account.id) && month.contains(t.date))
            .map(|t| t.amount)
            .sum()
    };
    let (deposited, withdrawn) = (in_month(TxKind::SavingsDeposit), in_month(TxKind::SavingsWithdrawal));
    SavingsStatus {
        account_id: account.id,
        name: account.name.clone(),
        balance: savings_balance(data, account),
        deposited,
        withdrawn,
        security_deposit: account.security_deposit,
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
                opening_billed: None,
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
            debit: None,
            recipient: None,
        })
            .unwrap();
    }

    /// Billing date the 10th, due the 20th, added Dec 19 with 7,246 owed.
    fn added_between_billing_and_due(opening_billed: Option<i64>) -> (AppData, u64) {
        let mut data = AppData::default();
        let id = data
            .add_card(CardInput {
                name: "Mastercard".into(),
                limit: 5_000_000,
                due_day: 20,
                statement_day: Some(10),
                apr_bps: 0,
                opening_balance: 724_600,
                opening_date: d(12, 19),
                opening_billed,
            })
            .unwrap();
        (data, id)
    }

    #[test]
    fn bill_already_paid_when_card_was_added() {
        let (data, id) = added_between_billing_and_due(Some(0));
        let card = data.card(id).unwrap();
        assert_eq!(bill_waiting_when_added(card), Some((d(12, 10), d(12, 20))));
        let s = card_status(&data, card, d(12, 19), YearMonth::new(2026, 12));
        let jan20 = NaiveDate::from_ymd_opt(2027, 1, 20).unwrap();
        assert_eq!(s.next_due, jan20);
        assert!(s.statement_open);
        assert_eq!(s.amount_due, 724_600);
        assert_eq!(s.overdue, None);
        let bills = card_bills(&data, card, d(12, 19));
        assert_eq!(bills.len(), 1, "no empty Dec 20 bill: {bills:?}");
        assert_eq!((bills[0].due, bills[0].status), (jan20, BillStatus::Open));
        assert_eq!((bills[0].billed, bills[0].from_before, bills[0].carried_over()), (724_600, 724_600, 0));
        // Still fine after Dec 20 passes: nothing overdue.
        let later = card_status(&data, card, d(12, 22), YearMonth::new(2026, 12));
        assert_eq!((later.overdue, later.next_due), (None, jan20));
    }

    #[test]
    fn part_of_the_balance_still_on_the_bill() {
        let (mut data, id) = added_between_billing_and_due(Some(200_000));
        let card = data.card(id).unwrap().clone();
        let s = card_status(&data, &card, d(12, 19), YearMonth::new(2026, 12));
        assert_eq!((s.next_due, s.amount_due), (d(12, 20), 200_000));
        // Paying it moves on to the January bill, which holds the rest.
        tx(&mut data, TxKind::CardPayment, id, d(12, 19), 200_000);
        let s = card_status(&data, &card, d(12, 19), YearMonth::new(2026, 12));
        assert_eq!((s.next_due, s.amount_due), (NaiveDate::from_ymd_opt(2027, 1, 20).unwrap(), 524_600));
        let bills = card_bills(&data, &card, d(12, 19));
        assert_eq!(bills[0].from_before, 524_600);
        assert_eq!(bills[1].status, BillStatus::Paid);
        // Unpaid, it carries over onto the January bill as left over.
        let (data, id) = added_between_billing_and_due(Some(200_000));
        let jan = card_bills(&data, data.card(id).unwrap(), NaiveDate::from_ymd_opt(2027, 1, 11).unwrap());
        let jan20 = jan.iter().find(|b| b.due == NaiveDate::from_ymd_opt(2027, 1, 20).unwrap()).unwrap();
        assert_eq!((jan20.billed, jan20.from_before, jan20.carried_over()), (724_600, 524_600, 200_000));
        // Older data without the answer keeps treating it all as billed.
        let (data, id) = added_between_billing_and_due(None);
        let s = card_status(&data, data.card(id).unwrap(), d(12, 19), YearMonth::new(2026, 12));
        assert_eq!((s.next_due, s.amount_due), (d(12, 20), 724_600));
    }

    #[test]
    fn paid_statement_moves_on_to_the_next_bill() {
        let (mut data, id) = setup(0);
        tx(&mut data, TxKind::Expense, id, d(11, 20), 100_000); // billed Nov 25, due Dec 15
        tx(&mut data, TxKind::Expense, id, d(11, 28), 30_000); // next bill
        let card = data.card(id).unwrap().clone();
        let before = card_status(&data, &card, d(12, 1), YearMonth::new(2026, 12));
        assert_eq!((before.next_due, before.amount_due), (d(12, 15), 100_000));
        tx(&mut data, TxKind::CardPayment, id, d(12, 2), 100_000);
        let after = card_status(&data, &card, d(12, 2), YearMonth::new(2026, 12));
        assert_eq!(after.next_due, NaiveDate::from_ymd_opt(2027, 1, 15).unwrap());
        assert!(after.statement_open);
        assert_eq!(after.amount_due, 30_000);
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

    fn bill(data: &AppData, id: u64, today: NaiveDate, due: NaiveDate) -> Bill {
        let card = data.card(id).unwrap();
        card_bills(data, card, today).into_iter().find(|b| b.due == due).expect("bill listed")
    }

    #[test]
    fn bill_paid_by_due_date() {
        let (mut data, id) = setup(0);
        tx(&mut data, TxKind::Expense, id, d(10, 20), 100_000);
        tx(&mut data, TxKind::CardPayment, id, d(11, 10), 100_000);
        let card = data.card(id).unwrap();
        let bills = card_bills(&data, card, d(11, 20));
        // Open Dec 15 cycle, then the Nov 15 bill; the empty bill before opening is skipped.
        assert_eq!(bills.iter().map(|b| b.due).collect::<Vec<_>>(), vec![d(12, 15), d(11, 15)]);
        let b = &bills[1];
        assert_eq!(b.billing_date, d(10, 25));
        assert_eq!(b.period_start, d(10, 1));
        assert_eq!((b.purchases, b.purchase_count), (100_000, 1));
        assert_eq!((b.billed, b.paid_on_time, b.paid_late, b.left), (100_000, 100_000, 0, 0));
        assert_eq!(b.status, BillStatus::Paid);
        assert_eq!(b.paid(), 100_000);
    }

    #[test]
    fn bill_overdue_after_partial_late_payment() {
        let (mut data, id) = setup(0);
        tx(&mut data, TxKind::Expense, id, d(10, 20), 100_000);
        tx(&mut data, TxKind::CardPayment, id, d(11, 18), 30_000);
        let b = bill(&data, id, d(11, 20), d(11, 15));
        assert_eq!((b.billed, b.paid_on_time, b.paid_late, b.left), (100_000, 0, 30_000, 70_000));
        assert_eq!(b.status, BillStatus::Overdue);
        assert_eq!(b.status.label(), "Overdue");
    }

    #[test]
    fn bill_paid_late() {
        let (mut data, id) = setup(0);
        tx(&mut data, TxKind::Expense, id, d(10, 20), 100_000);
        tx(&mut data, TxKind::CardPayment, id, d(11, 10), 40_000);
        tx(&mut data, TxKind::CardPayment, id, d(11, 18), 60_000);
        let b = bill(&data, id, d(11, 20), d(11, 15));
        assert_eq!((b.paid_on_time, b.paid_late, b.left), (40_000, 60_000, 0));
        assert_eq!(b.status, BillStatus::PaidLate);
    }

    #[test]
    fn open_cycle_collects_new_purchases() {
        let (mut data, id) = setup(0);
        tx(&mut data, TxKind::Expense, id, d(11, 20), 100_000); // billed Nov 25, due Dec 15
        tx(&mut data, TxKind::Expense, id, d(11, 28), 40_000); // open cycle, billed Dec 25
        let card = data.card(id).unwrap();
        let bills = card_bills(&data, card, d(12, 1));
        let open = &bills[0];
        assert_eq!(open.due, NaiveDate::from_ymd_opt(2027, 1, 15).unwrap());
        assert_eq!(open.billing_date, d(12, 25));
        assert_eq!(open.period_start, d(11, 26));
        assert_eq!(open.status, BillStatus::Open);
        assert_eq!((open.purchases, open.purchase_count), (40_000, 1));
        // The Dec 15 bill isn't paid yet, so the running total carries it.
        assert_eq!((open.billed, open.carried_over()), (140_000, 100_000));
        let next = &bills[1];
        assert_eq!(next.due, d(12, 15));
        assert_eq!(next.status, BillStatus::Unpaid);
        assert_eq!((next.billed, next.left), (100_000, 100_000));
    }

    #[test]
    fn first_bill_covers_opening_balance() {
        let (mut data, id) = setup(250_000);
        let b = bill(&data, id, d(10, 5), d(10, 15));
        assert!(b.opening_balance);
        assert_eq!(b.billing_date, d(9, 25));
        assert_eq!((b.billed, b.purchases, b.left), (250_000, 0, 250_000));
        assert_eq!(b.status, BillStatus::Unpaid);
        assert_eq!(b.carried_over(), 0);

        tx(&mut data, TxKind::CardPayment, id, d(10, 10), 250_000);
        let b = bill(&data, id, d(10, 12), d(10, 15));
        assert_eq!((b.paid_on_time, b.left), (250_000, 0));
        assert_eq!(b.status, BillStatus::Paid);
        assert_eq!(bill(&data, id, d(10, 12), d(11, 15)).billed, 0);
    }

    #[test]
    fn bills_without_statement_day_close_three_weeks_before_due() {
        let (mut data, id) = setup(0);
        data.cards[0].statement_day = None;
        tx(&mut data, TxKind::Expense, id, d(11, 20), 100_000);
        let card = data.card(id).unwrap();
        let bills = card_bills(&data, card, d(12, 1));
        assert_eq!(bills[0].due, NaiveDate::from_ymd_opt(2027, 1, 15).unwrap());
        assert_eq!(bills[0].billing_date, d(12, 25));
        assert_eq!(bills[0].status, BillStatus::Open);
        let b = &bills[1];
        assert_eq!((b.due, b.billing_date, b.period_start), (d(12, 15), d(11, 24), d(10, 26)));
        assert_eq!((b.billed, b.purchase_count, b.status), (100_000, 1, BillStatus::Unpaid));
    }

    #[test]
    fn bills_are_capped_and_newest_first() {
        let (mut data, id) = setup(0);
        data.cards[0].opening_date = d(1, 1);
        let card = data.card(id).unwrap();
        let bills = card_bills(&data, card, NaiveDate::from_ymd_opt(2027, 6, 1).unwrap());
        assert_eq!(bills.len(), MAX_BILLS);
        assert!(bills.windows(2).all(|w| w[0].due > w[1].due));
    }

    /// Every day across a few months, the bills agree with `card_status`.
    #[test]
    fn bills_agree_with_card_status() {
        let check = |data: &AppData, today: NaiveDate| {
            for card in &data.cards {
                let s = card_status(data, card, today, YearMonth::of(today));
                let bills = card_bills(data, card, today);
                match bills.iter().find(|b| b.due == s.next_due) {
                    Some(b) => {
                        assert_eq!(b.left, s.amount_due, "{} due {} on {today}", card.name, b.due);
                        assert_eq!(b.status == BillStatus::Open, s.statement_open);
                        assert_eq!(b.billing_date, s.statement_close);
                    }
                    None => assert_eq!(s.amount_due, 0),
                }
                let prev = due_before(card, today);
                let prev_bill = bills.iter().find(|b| b.due == prev);
                match s.overdue {
                    Some((due, amount)) => {
                        let b = prev_bill.expect("overdue bill listed");
                        assert_eq!((b.due, b.left, b.status), (due, amount, BillStatus::Overdue));
                    }
                    None => assert!(prev_bill.is_none_or(|b| b.status != BillStatus::Overdue)),
                }
            }
        };

        let (mut data, id) = setup(120_000);
        tx(&mut data, TxKind::Expense, id, d(10, 3), 50_000);
        tx(&mut data, TxKind::Expense, id, d(10, 26), 80_000);
        tx(&mut data, TxKind::CardPayment, id, d(10, 14), 100_000);
        tx(&mut data, TxKind::CardPayment, id, d(11, 20), 90_000);
        tx(&mut data, TxKind::Expense, id, d(12, 2), 30_000);
        tx(&mut data, TxKind::CardPayment, id, d(12, 15), 10_000);
        let sample = crate::sample::sample_data(d(12, 19));
        for offset in 0..150 {
            let today = d(10, 1) + Duration::days(offset);
            check(&data, today);
            check(&sample, today);
        }
    }

    #[test]
    fn a_security_deposit_is_not_savings() {
        use crate::analysis::MonthSummary;
        use crate::wallet::{WalletKind, all_accounts};
        let today = d(12, 20);
        let month = YearMonth::of(today);
        // Saved by an older version: no such field.
        let mut json = serde_json::to_value(AppData::default()).unwrap();
        json["savings"] = serde_json::json!([{ "id": 50, "name": "UnionBank deposit", "opening_balance": 2_000_000 }]);
        json["next_id"] = 60.into();
        let mut data = serde_json::from_value::<AppData>(json).unwrap().normalize();
        assert!(data.has_savings());
        data.set_security_deposit(50, true).unwrap();
        assert!(!data.has_savings() && data.is_security_deposit(Some(50)));
        let fund = data.add_savings("Fund", 100_000).unwrap();
        let kinds: Vec<_> = all_accounts(&data).iter().map(|e| (e.id, e.kind)).collect();
        assert_eq!(kinds, [(fund, WalletKind::Savings), (50, WalletKind::Deposit)]);

        // The bank gives it back: its balance drops, and it's neither income
        // nor money taken from savings.
        tx(&mut data, TxKind::SavingsWithdrawal, 50, today, 500_000);
        tx(&mut data, TxKind::SavingsDeposit, fund, today, 30_000);
        let s = MonthSummary::compute(&data, month, today);
        assert_eq!((s.moved_to_savings, s.taken_from_savings, s.extra_income), (30_000, 0, 0));
        assert_eq!(savings_status(&data, data.savings_account(50).unwrap(), month).balance, 1_500_000);
        let ai = crate::ai::snapshot(&data, today).to_string();
        assert!(ai.contains(r#""savings_total":"#) && ai.contains("security_deposits_held_by_banks_not_usable"));
        // Kept when the data is saved and loaded.
        let saved = serde_json::to_string(&data).unwrap();
        assert!(serde_json::from_str::<AppData>(&saved).unwrap().is_security_deposit(Some(50)));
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
                debit: None,
                recipient: None,
            })
            .unwrap();
        }
        let s = savings_status(&data, data.savings_account(id).unwrap(), YearMonth::new(2026, 12));
        assert_eq!(s.balance, 180_000);
        assert_eq!(s.deposited, 50_000);
        assert_eq!(s.withdrawn, 20_000);
    }
}
