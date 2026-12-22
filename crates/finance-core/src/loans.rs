//! Loans: cash borrowed (Maya, Atome, a bank) and paid back monthly.
//!
//! Borrowed money isn't income and paying it back isn't spending: what it
//! bought counted already. Both are transfers (`TxKind::LoanReceived` and
//! `TxKind::LoanPayment`, with `account` = the loan). A month's payments are
//! set aside from its plan instead ([`AppData::loan_reserve`]).

use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};

use crate::model::{AppData, DataError, TxInput, TxKind};
use crate::month::YearMonth;

pub const MAX_LOAN_MONTHS: u8 = 60;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Loan {
    pub id: u64,
    pub name: String,
    /// Cash received, after any fee the lender took out first.
    pub received: i64,
    /// Each monthly payment, interest and fees included.
    pub payment: i64,
    /// How many payments there are.
    pub months: u8,
    pub first_due: NaiveDate,
    /// Payments already made when the loan was added to Runway.
    #[serde(default)]
    pub paid_before: u8,
    /// The day it was added: payments dated earlier are in `paid_before`.
    /// `None` in older data, where every payment counts.
    #[serde(default)]
    pub added_on: Option<NaiveDate>,
    #[serde(default)]
    pub color_slot: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoanInput {
    pub name: String,
    pub received: i64,
    pub payment: i64,
    pub months: u8,
    pub first_due: NaiveDate,
    pub paid_before: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoanStatus {
    pub loan_id: u64,
    pub name: String,
    pub received: i64,
    /// Everything to pay back.
    pub total: i64,
    pub left: i64,
    /// Interest and fees: `total - received`.
    pub cost: i64,
    pub payment: i64,
    pub months: u8,
    /// Payments made in full.
    pub payments_done: u8,
    /// The next payment from today on, and what's left of it.
    pub next: Option<(NaiveDate, i64)>,
    /// Missed: the first missed date and everything unpaid up to today.
    pub overdue: Option<(NaiveDate, i64)>,
    pub last_due: NaiveDate,
}

impl Loan {
    pub fn total(&self) -> i64 {
        self.payment * self.months as i64
    }

    /// When payment `k` (from 1) is due.
    fn due(&self, k: u8) -> NaiveDate {
        YearMonth::of(self.first_due).add_months(k as i32 - 1).day(self.first_due.day())
    }
}

fn paid(data: &AppData, loan: &Loan) -> i64 {
    let recorded: i64 = data
        .transactions
        .iter()
        .filter(|t| t.kind == TxKind::LoanPayment && t.account == Some(loan.id) && loan.added_on.is_none_or(|a| t.date >= a))
        .map(|t| t.amount)
        .sum();
    loan.payment * loan.paid_before as i64 + recorded
}

/// What's still to pay, by due date. Money paid covers the oldest first.
pub(crate) fn unpaid(data: &AppData, loan: &Loan) -> Vec<(NaiveDate, i64)> {
    let paid = paid(data, loan);
    (1..=loan.months)
        .map(|k| (loan.due(k), (loan.payment * k as i64 - paid).clamp(0, loan.payment)))
        .filter(|(_, left)| *left > 0)
        .collect()
}

pub fn loan_status(data: &AppData, loan: &Loan, today: NaiveDate) -> LoanStatus {
    let unpaid = unpaid(data, loan);
    let missed: Vec<_> = unpaid.iter().filter(|(due, _)| *due < today).collect();
    LoanStatus {
        loan_id: loan.id,
        name: loan.name.clone(),
        received: loan.received,
        total: loan.total(),
        left: unpaid.iter().map(|(_, left)| left).sum(),
        cost: (loan.total() - loan.received).max(0),
        payment: loan.payment,
        months: loan.months,
        payments_done: loan.months - unpaid.len() as u8,
        next: unpaid.iter().find(|(due, _)| *due >= today).copied(),
        overdue: missed.first().map(|(due, _)| (*due, missed.iter().map(|(_, left)| left).sum())),
        last_due: loan.due(loan.months),
    }
}

pub fn loan_statuses(data: &AppData, today: NaiveDate) -> Vec<LoanStatus> {
    data.loans.iter().map(|l| loan_status(data, l, today)).collect()
}

impl AppData {
    pub fn loan(&self, id: u64) -> Option<&Loan> {
        self.loans.iter().find(|l| l.id == id)
    }

    /// What loans take from a month's pay: payments made in it, and the ones
    /// still due in it (for the current month, also those missed before).
    pub fn loan_reserve(&self, month: YearMonth, today: NaiveDate) -> i64 {
        let made: i64 = self
            .transactions
            .iter()
            .filter(|t| t.kind == TxKind::LoanPayment && month.contains(t.date))
            .map(|t| t.amount)
            .sum();
        let current = YearMonth::of(today);
        if month < current {
            return made;
        }
        let due: i64 = self
            .loans
            .iter()
            .flat_map(|l| unpaid(self, l))
            .filter(|(due, _)| month.contains(*due) || (month == current && *due < today))
            .map(|(_, left)| left)
            .sum();
        made + due
    }

    fn check_loan(&self, input: &LoanInput, except: u64) -> Result<String, DataError> {
        let name = input.name.trim();
        if name.is_empty() {
            return Err(DataError::EmptyName);
        }
        if self.name_taken(name, except) {
            return Err(DataError::DuplicateName);
        }
        if input.received <= 0 || input.payment <= 0 {
            return Err(DataError::InvalidAmount);
        }
        if input.payment * (input.months as i64) < input.received {
            return Err(DataError::LoanTooSmall);
        }
        if input.months == 0 || input.months > MAX_LOAN_MONTHS || input.paid_before > input.months {
            return Err(DataError::InvalidMonths);
        }
        Ok(name.to_string())
    }

    /// Adds a loan. `got`: when the cash arrived and in which account (`None`
    /// = cash), to record it; leave it out if it's already in a balance.
    pub fn add_loan(&mut self, input: LoanInput, got: Option<(NaiveDate, Option<u64>)>, today: NaiveDate) -> Result<u64, DataError> {
        let name = self.check_loan(&input, 0)?;
        if let Some((_, Some(debit))) = got
            && self.debit_account(debit).is_none()
        {
            return Err(DataError::MissingDebit);
        }
        let id = self.take_id();
        self.loans.push(Loan {
            id,
            name,
            received: input.received,
            payment: input.payment,
            months: input.months,
            first_due: input.first_due,
            paid_before: input.paid_before,
            added_on: Some(today),
            color_slot: None,
        });
        self.assign_wallet_colors();
        if let Some((date, debit)) = got {
            self.add_transaction(TxInput {
                kind: TxKind::LoanReceived,
                amount: input.received,
                category_id: 0,
                date,
                note: String::new(),
                account: Some(id),
                goal: None,
                debit,
                recipient: None,
            })?;
        }
        Ok(id)
    }

    pub fn update_loan(&mut self, id: u64, input: LoanInput) -> Result<(), DataError> {
        let name = self.check_loan(&input, id)?;
        let loan = self.loans.iter_mut().find(|l| l.id == id).ok_or(DataError::NotFound)?;
        *loan = Loan {
            id,
            name,
            received: input.received,
            payment: input.payment,
            months: input.months,
            first_due: input.first_due,
            paid_before: input.paid_before,
            added_on: loan.added_on,
            color_slot: loan.color_slot,
        };
        Ok(())
    }

    /// Removes a loan with the money recorded coming from it and paid to it.
    pub fn delete_loan(&mut self, id: u64) -> Result<(), DataError> {
        let idx = self.loans.iter().position(|l| l.id == id).ok_or(DataError::NotFound)?;
        self.loans.remove(idx);
        self.transactions.retain(|t| !(t.kind.is_loan() && t.account == Some(id)));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::MonthSummary;
    use crate::debit::{AccountKind, DebitInput, debit_balance_on};
    use crate::today::SpendToday;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn maya() -> LoanInput {
        LoanInput {
            name: "Maya loan".into(),
            received: 1_000_000,
            payment: 190_000,
            months: 6,
            first_due: d(2026, 12, 31),
            paid_before: 0,
        }
    }

    /// 30,000 a month, 20,000 in the bank, and 10,000 borrowed on Dec 5.
    fn setup() -> (AppData, u64, u64) {
        let mut data = AppData::default();
        data.settings.salary = 3_000_000;
        data.settings.savings_goal_pct = 0;
        let input = DebitInput { name: "Bank".into(), paydays: vec![], kind: AccountKind::Bank };
        let bank = data.add_debit(input, 2_000_000, d(2026, 12, 1)).unwrap();
        let loan = data.add_loan(maya(), Some((d(2026, 12, 5), Some(bank))), d(2026, 12, 5)).unwrap();
        (data, bank, loan)
    }

    fn pay(data: &mut AppData, loan: u64, amount: i64, date: NaiveDate, debit: Option<u64>) -> u64 {
        data.add_transaction(TxInput {
            kind: TxKind::LoanPayment,
            amount,
            category_id: 0,
            date,
            note: String::new(),
            account: Some(loan),
            goal: None,
            debit,
            recipient: None,
        })
        .unwrap()
    }

    #[test]
    fn borrowed_money_is_not_income_and_paying_back_is_not_spending() {
        let (mut data, bank, loan) = setup();
        let today = d(2026, 12, 20);
        let month = YearMonth::new(2026, 12);
        let balance = |data: &AppData| debit_balance_on(data, data.debit_account(bank).unwrap(), today);
        assert_eq!(balance(&data), 3_000_000);
        let s = MonthSummary::compute(&data, month, today);
        assert_eq!((s.income(), s.spent, s.loan_payments, s.spendable()), (3_000_000, 0, 190_000, 2_810_000));
        pay(&mut data, loan, 190_000, today, Some(bank));
        assert_eq!(balance(&data), 2_810_000);
        // Paying what was set aside doesn't change the plan.
        let s = MonthSummary::compute(&data, month, today);
        assert_eq!((s.income(), s.spent, s.spendable()), (3_000_000, 0, 2_810_000));
        assert_eq!(MonthSummary::compute(&data, month.next(), today).loan_payments, 190_000);
        assert_eq!(MonthSummary::compute(&data, month.add_months(6), today).loan_payments, 0);
    }

    #[test]
    fn status_follows_the_schedule() {
        let (mut data, _, id) = setup();
        let at = |data: &AppData, today| loan_status(data, data.loan(id).unwrap(), today);
        let s = at(&data, d(2026, 12, 20));
        assert_eq!((s.total, s.left, s.cost, s.payments_done), (1_140_000, 1_140_000, 140_000, 0));
        assert_eq!((s.next, s.overdue), (Some((d(2026, 12, 31), 190_000)), None));
        assert_eq!(s.last_due, d(2027, 5, 31));
        // Part of the first payment: the rest is still due, then it's late.
        pay(&mut data, id, 100_000, d(2026, 12, 28), None);
        assert_eq!(at(&data, d(2026, 12, 31)).next, Some((d(2026, 12, 31), 90_000)));
        let s = at(&data, d(2027, 3, 1));
        // Jan 31 and Feb 28 too.
        assert_eq!(s.overdue, Some((d(2026, 12, 31), 470_000)));
        assert_eq!(s.next, Some((d(2027, 3, 31), 190_000)));
        // Paid off early.
        pay(&mut data, id, 1_040_000, d(2027, 3, 1), None);
        let s = at(&data, d(2027, 3, 1));
        assert_eq!((s.left, s.payments_done, s.next, s.overdue), (0, 6, None, None));
    }

    #[test]
    fn a_loan_from_before_runway() {
        let (mut data, bank, _) = setup();
        let before = debit_balance_on(&data, data.debit_account(bank).unwrap(), d(2026, 12, 20));
        let old = LoanInput { name: "Atome cash".into(), first_due: d(2026, 10, 15), paid_before: 2, ..maya() };
        let id = data.add_loan(old, None, d(2026, 12, 10)).unwrap();
        assert_eq!(debit_balance_on(&data, data.debit_account(bank).unwrap(), d(2026, 12, 20)), before);
        let s = loan_status(&data, data.loan(id).unwrap(), d(2026, 12, 10));
        assert_eq!((s.payments_done, s.left, s.next), (2, 760_000, Some((d(2026, 12, 15), 190_000))));
        // Recording one of those two later doesn't take it off twice.
        pay(&mut data, id, 190_000, d(2026, 11, 15), None);
        assert_eq!(loan_status(&data, data.loan(id).unwrap(), d(2026, 12, 10)), s);
        pay(&mut data, id, 190_000, d(2026, 12, 10), None);
        assert_eq!(loan_status(&data, data.loan(id).unwrap(), d(2026, 12, 10)).left, 570_000);
    }

    #[test]
    fn rejects_what_cannot_be() {
        let (mut data, _, loan) = setup();
        let mut add = |i: LoanInput| data.add_loan(i, None, d(2026, 12, 5)).unwrap_err();
        assert_eq!(add(maya()), DataError::DuplicateName);
        let new = LoanInput { name: "New".into(), ..maya() };
        assert_eq!(add(LoanInput { payment: 0, ..new.clone() }), DataError::InvalidAmount);
        assert_eq!(add(LoanInput { payment: 100_000, ..new.clone() }), DataError::LoanTooSmall);
        assert_eq!(add(LoanInput { months: 61, ..new.clone() }), DataError::InvalidMonths);
        assert_eq!(add(LoanInput { paid_before: 7, ..new }), DataError::InvalidMonths);
        data.delete_loan(loan).unwrap();
        assert!(data.transactions.is_empty() && data.loans.is_empty());
    }

    #[test]
    fn todays_limit_keeps_money_for_the_payment() {
        let (mut data, _, id) = setup();
        let t = SpendToday::compute(&data, d(2026, 12, 20));
        assert_eq!(t.accounts[0].kept[0].name, "Maya loan");
        assert_eq!(t.accounts[0].free, 2_810_000);
        let late = SpendToday::compute(&data, d(2027, 1, 5));
        assert!(late.advice(crate::money::PESO).starts_with("Pay Maya loan first: ₱1,900 was due Dec 31."));
        let titles: Vec<String> = crate::insights::generate(
            &data,
            &MonthSummary::compute(&data, YearMonth::new(2027, 1), d(2027, 1, 5)),
            None,
        )
        .into_iter()
        .map(|i| i.title)
        .collect();
        assert!(titles.iter().any(|t| t == "Maya loan payment of ₱1,900 was due Dec 31"), "{titles:?}");
        pay(&mut data, id, 190_000, d(2027, 1, 5), None);
        assert!(!SpendToday::compute(&data, d(2027, 1, 5)).advice(crate::money::PESO).contains("first"));
        assert!(crate::ai::snapshot(&data, d(2027, 1, 5)).to_string().contains(r#""loans":[{"#));
    }

    #[test]
    fn saved_loaded_and_repaired() {
        let (data, _, loan) = setup();
        let json = serde_json::to_string(&data).unwrap();
        let loaded: AppData = serde_json::from_str::<AppData>(&json).unwrap().normalize();
        assert_eq!((&loaded.loans, &loaded.transactions), (&data.loans, &data.transactions));
        // Its money goes with a loan that's missing.
        let mut broken = data.clone();
        broken.loans.clear();
        assert!(broken.normalize().transactions.is_empty());
        // Two devices each add one while apart.
        let (mut a, mut b) = (data.clone(), data.clone());
        let extra = |name: &str| LoanInput { name: name.into(), ..maya() };
        a.add_loan(extra("Atome cash"), Some((d(2026, 12, 6), None)), d(2026, 12, 6)).unwrap();
        b.add_loan(extra("Bank loan"), Some((d(2026, 12, 7), None)), d(2026, 12, 7)).unwrap();
        let merged = crate::sync::merge(Some(&data), &a, &b);
        assert_eq!(merged.loans.len(), 3);
        for l in &merged.loans {
            assert_eq!(merged.transactions.iter().filter(|t| t.account == Some(l.id)).count(), 1, "{}", l.name);
        }
        assert!(merged.loan(loan).is_some());
    }
}
