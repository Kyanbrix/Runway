//! Debit cards (bank accounts you spend from directly): their balance, where
//! the salary lands, and whether they can cover the credit-card bills.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::model::{AppData, DataError, Transaction, TxKind};
use crate::month::YearMonth;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DebitAccount {
    pub id: u64,
    pub name: String,
    /// The balance as of `balance_date`, as the bank showed it.
    pub balance: i64,
    pub balance_date: NaiveDate,
    /// Transactions with ids from here on, dated `balance_date`, were entered
    /// after the balance was set and still count. Earlier ones on that day are
    /// already part of `balance`.
    #[serde(default)]
    pub balance_from_id: u64,
    /// Days of the month the salary lands here (none, one, or two for
    /// semi-monthly pay). The monthly salary is split evenly between them.
    #[serde(default)]
    pub paydays: Vec<u8>,
    /// Paydays from this day on only count once the salary is confirmed (see
    /// `salary`). `None` until [`AppData::ask_for_salaries`].
    #[serde(default)]
    pub confirm_salary_from: Option<NaiveDate>,
    /// Card colour on the wallet, 0..`wallet::WALLET_COLORS`. Filled in on
    /// load for accounts saved before colours existed.
    #[serde(default)]
    pub color_slot: Option<u8>,
    /// Shown in its colour instead of as the bank's real card (`card_design`).
    #[serde(default)]
    pub plain_card: bool,
    /// A bank account or an e-wallet (GCash, Maya). Both work the same way.
    #[serde(default)]
    pub kind: AccountKind,
}

/// What kind of account money sits in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountKind {
    #[default]
    Bank,
    EWallet,
}

/// Fields for a new or edited debit card or e-wallet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebitInput {
    pub name: String,
    pub paydays: Vec<u8>,
    pub kind: AccountKind,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DebitStatus {
    pub account_id: u64,
    pub name: String,
    pub balance: i64,
    /// Money in during the month being viewed (salary, income, savings withdrawals).
    pub month_in: i64,
    /// Money out during the month being viewed (purchases, card bills, savings).
    pub month_out: i64,
    /// The latest day the next salary is expected.
    pub next_payday: Option<NaiveDate>,
    /// The earliest, when it can come sooner.
    pub payday_from: Option<NaiveDate>,
    /// Salary arriving on each payday.
    pub payday_amount: i64,
    pub kind: AccountKind,
}

impl DebitAccount {
    /// +amount for money in, -amount for money out, 0 if the transaction doesn't touch it.
    pub(crate) fn flow(&self, t: &Transaction) -> i64 {
        if t.kind == TxKind::Move {
            let out = if t.debit == Some(self.id) { -t.amount } else { 0 };
            let into = if t.account == Some(self.id) { t.amount } else { 0 };
            return out + into;
        }
        if t.debit != Some(self.id) {
            return 0;
        }
        match t.kind {
            TxKind::Income | TxKind::SavingsWithdrawal | TxKind::LoanReceived => t.amount,
            TxKind::Expense | TxKind::CardPayment | TxKind::SavingsDeposit | TxKind::LoanPayment | TxKind::Move => -t.amount,
        }
    }

    /// Whether a transaction happened after the balance was last set.
    fn after_balance(&self, t: &Transaction) -> bool {
        // A bank statement's rows from the day the balance was set are taken
        // to be in it already: both come from the bank.
        t.date > self.balance_date
            || (t.date == self.balance_date && t.id >= self.balance_from_id && t.bank_ref.is_none())
    }

    /// Salary counted by date alone, on paydays in `(from, to]`.
    fn salary_between(&self, data: &AppData, from: NaiveDate, to: NaiveDate) -> i64 {
        let salary = data.settings.salary;
        if self.paydays.is_empty() || salary <= 0 || to <= from {
            return 0;
        }
        let per = self.payday_amounts(salary);
        let mut total = 0;
        let mut month = YearMonth::of(from);
        while month <= YearMonth::of(to) {
            for (i, day) in self.payday_days(month).into_iter().enumerate() {
                if day > from && day <= to && self.counted_by_date(day) && data.salary_receipt(month, i).is_none() {
                    total += per[i];
                }
            }
            month = month.next();
        }
        total
    }

    /// Payday dates in a month, in order. Two paydays that fall on the same
    /// date in a short month still count twice.
    pub(crate) fn payday_days(&self, month: YearMonth) -> Vec<NaiveDate> {
        let mut days: Vec<u8> = self.paydays.clone();
        days.sort_unstable();
        days.into_iter().map(|d| month.day(d as u32)).collect()
    }

    /// The salary split across paydays; the first one takes any odd centavo.
    pub(crate) fn payday_amounts(&self, salary: i64) -> Vec<i64> {
        let n = self.paydays.len().max(1) as i64;
        let base = salary / n;
        (0..n).map(|i| if i == 0 { base + salary % n } else { base }).collect()
    }

    pub fn next_payday(&self, today: NaiveDate) -> Option<NaiveDate> {
        let mut month = YearMonth::of(today);
        for _ in 0..2 {
            if let Some(d) = self.payday_days(month).into_iter().find(|d| *d > today) {
                return Some(d);
            }
            month = month.next();
        }
        None
    }
}

/// The balance at the end of `date`.
pub fn debit_balance_on(data: &AppData, account: &DebitAccount, date: NaiveDate) -> i64 {
    let flows: i64 = data
        .transactions
        .iter()
        .filter(|t| !data.balances_fixed() && t.date <= date && account.after_balance(t))
        .map(|t| account.flow(t))
        .sum();
    let received: i64 = data
        .salary_receipts
        .iter()
        .filter(|r| r.account == account.id && r.date <= date && !r.in_balance)
        .filter(|r| r.date > account.balance_date || (r.date == account.balance_date && r.id >= account.balance_from_id))
        .map(|r| r.amount)
        .sum();
    account.balance + flows + received + account.salary_between(data, account.balance_date, date)
}

/// The balance to count on for a day ahead: adds the salary expected by then.
pub fn debit_balance_expected(data: &AppData, account: &DebitAccount, today: NaiveDate, date: NaiveDate) -> i64 {
    let coming: i64 = data
        .unconfirmed_salaries(YearMonth::of(date).next())
        .iter()
        .filter(|s| s.account == account.id && s.latest >= today && s.latest <= date && date > today)
        .map(|s| s.amount)
        .sum();
    debit_balance_on(data, account, date) + coming
}

pub fn debit_status(data: &AppData, account: &DebitAccount, today: NaiveDate, month: YearMonth) -> DebitStatus {
    let (mut month_in, mut month_out) = (0, 0);
    for t in data.transactions.iter().filter(|t| month.contains(t.date) && t.date <= today) {
        let f = account.flow(t);
        if f > 0 {
            month_in += f;
        } else {
            month_out -= f;
        }
    }
    // A report of the month's activity, independent of when the balance was last set.
    let month_end = month.day(month.days()).min(today);
    let before_month = month.first_day().pred_opt().unwrap_or(month.first_day());
    month_in += account.salary_between(data, before_month, month_end);
    month_in += data
        .salary_receipts
        .iter()
        .filter(|r| r.account == account.id && month.contains(r.date) && r.date <= today)
        .map(|r| r.amount)
        .sum::<i64>();
    let next = data.next_salary(today).filter(|s| s.account == account.id);
    DebitStatus {
        account_id: account.id,
        name: account.name.clone(),
        balance: debit_balance_on(data, account, today),
        month_in,
        month_out,
        next_payday: next.map(|s| s.latest).or_else(|| account.next_payday(today)),
        payday_from: next.filter(|s| s.earliest < s.latest).map(|s| s.earliest),
        payday_amount: account.payday_amounts(data.settings.salary).first().copied().unwrap_or(0),
        kind: account.kind,
    }
}

pub fn debit_statuses(data: &AppData, today: NaiveDate, month: YearMonth) -> Vec<DebitStatus> {
    data.debit_accounts.iter().map(|a| debit_status(data, a, today, month)).collect()
}

fn check_paydays(paydays: &[u8]) -> Result<Vec<u8>, DataError> {
    if paydays.len() > 2 || paydays.iter().any(|d| !(1..=31).contains(d)) {
        return Err(DataError::InvalidDay);
    }
    let mut days = paydays.to_vec();
    days.sort_unstable();
    days.dedup();
    Ok(days)
}

impl AppData {
    pub fn debit_account(&self, id: u64) -> Option<&DebitAccount> {
        self.debit_accounts.iter().find(|a| a.id == id)
    }

    /// Adds a debit card holding `balance` at the end of `as_of`.
    pub fn add_debit(&mut self, input: DebitInput, balance: i64, as_of: NaiveDate) -> Result<u64, DataError> {
        let name = input.name.trim().to_string();
        if name.is_empty() {
            return Err(DataError::EmptyName);
        }
        if self.name_taken(&name, 0) {
            return Err(DataError::DuplicateName);
        }
        let paydays = check_paydays(&input.paydays)?;
        let id = self.take_id();
        let balance_from_id = self.next_id;
        if !paydays.is_empty() {
            self.clear_paydays();
        }
        self.debit_accounts.push(DebitAccount {
            id,
            name,
            balance,
            balance_date: as_of,
            balance_from_id,
            paydays,
            confirm_salary_from: None,
            color_slot: None,
            plain_card: false,
            kind: input.kind,
        });
        self.assign_wallet_colors();
        Ok(id)
    }

    pub fn update_debit(&mut self, id: u64, input: DebitInput) -> Result<(), DataError> {
        let name = input.name.trim().to_string();
        if name.is_empty() {
            return Err(DataError::EmptyName);
        }
        if self.name_taken(&name, id) {
            return Err(DataError::DuplicateName);
        }
        let paydays = check_paydays(&input.paydays)?;
        if self.debit_account(id).is_none() {
            return Err(DataError::NotFound);
        }
        let asking_from = self.debit_account(id).and_then(|a| a.confirm_salary_from);
        if !paydays.is_empty() {
            self.clear_paydays();
        }
        let acct = self.debit_accounts.iter_mut().find(|a| a.id == id).expect("checked above");
        acct.confirm_salary_from = asking_from.filter(|_| !paydays.is_empty());
        acct.name = name;
        acct.paydays = paydays;
        acct.kind = input.kind;
        Ok(())
    }

    /// Salary lands in one account only.
    fn clear_paydays(&mut self) {
        for a in self.debit_accounts.iter_mut() {
            a.paydays.clear();
            a.confirm_salary_from = None;
        }
    }

    /// Matches the balance to what the bank shows now. Everything recorded so
    /// far is treated as already included.
    pub fn set_debit_balance(&mut self, id: u64, balance: i64, today: NaiveDate) -> Result<(), DataError> {
        let next_id = self.next_id;
        let acct = self.debit_accounts.iter_mut().find(|a| a.id == id).ok_or(DataError::NotFound)?;
        acct.balance = balance;
        acct.balance_date = today;
        acct.balance_from_id = next_id;
        Ok(())
    }

    /// Removes a debit card or e-wallet. Its transactions stay and count as
    /// cash; a move that becomes cash to cash goes (its fee stays as spending).
    pub fn delete_debit(&mut self, id: u64) -> Result<(), DataError> {
        let idx = self.debit_accounts.iter().position(|a| a.id == id).ok_or(DataError::NotFound)?;
        self.debit_accounts.remove(idx);
        for t in self.transactions.iter_mut() {
            if t.debit == Some(id) {
                t.debit = None;
            }
            if t.kind == TxKind::Move && t.account == Some(id) {
                t.account = None;
            }
        }
        self.drop_empty_moves();
        for s in self.subscriptions.iter_mut().filter(|s| s.debit == Some(id)) {
            s.debit = None;
        }
        for a in self.savings.iter_mut().filter(|a| a.debit == Some(id)) {
            a.debit = None;
        }
        Ok(())
    }

    /// The account the salary lands in, if any.
    pub fn payday_account(&self) -> Option<&DebitAccount> {
        self.debit_accounts.iter().find(|a| !a.paydays.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::TxInput;

    fn d(m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, m, day).unwrap()
    }

    fn tx(kind: TxKind, amount: i64, date: NaiveDate, debit: Option<u64>) -> TxInput {
        TxInput { kind, amount, category_id: 2, date, note: String::new(), account: None, goal: None, debit, recipient: None }
    }

    fn setup(paydays: Vec<u8>) -> (AppData, u64) {
        let mut data = AppData::default();
        data.settings.salary = 4_000_000;
        let id = data.add_debit(DebitInput { name: "BPI Debit".into(), paydays, kind: crate::debit::AccountKind::Bank }, 1_000_000, d(12, 1)).unwrap();
        (data, id)
    }

    #[test]
    fn spending_and_income_move_the_balance() {
        let (mut data, id) = setup(vec![]);
        data.add_transaction(tx(TxKind::Expense, 250_000, d(12, 3), Some(id))).unwrap();
        data.add_transaction(tx(TxKind::Income, 100_000, d(12, 4), Some(id))).unwrap();
        data.add_transaction(tx(TxKind::Expense, 999_999, d(12, 4), None)).unwrap(); // cash
        let acct = data.debit_account(id).unwrap().clone();
        assert_eq!(debit_balance_on(&data, &acct, d(12, 2)), 1_000_000);
        assert_eq!(debit_balance_on(&data, &acct, d(12, 5)), 850_000);
        let s = debit_status(&data, &acct, d(12, 5), YearMonth::new(2026, 12));
        assert_eq!((s.month_in, s.month_out), (100_000, 250_000));
    }

    #[test]
    fn semi_monthly_salary_lands_on_paydays() {
        let (data, id) = setup(vec![30, 15]);
        let acct = data.debit_account(id).unwrap().clone();
        assert_eq!(acct.paydays, vec![15, 30]);
        assert_eq!(debit_balance_on(&data, &acct, d(12, 14)), 1_000_000);
        assert_eq!(debit_balance_on(&data, &acct, d(12, 15)), 3_000_000);
        assert_eq!(debit_balance_on(&data, &acct, d(12, 31)), 5_000_000);
        assert_eq!(acct.next_payday(d(12, 15)), Some(d(12, 30)));
        // February has no 30th: the second half lands on the 28th.
        let feb = debit_balance_on(&data, &acct, NaiveDate::from_ymd_opt(2027, 2, 28).unwrap());
        assert_eq!(feb, 1_000_000 + 4_000_000 * 3);
    }

    #[test]
    fn card_bills_and_savings_come_out_of_debit() {
        let (mut data, id) = setup(vec![]);
        let card = data
            .add_card(crate::model::CardInput {
                name: "Visa".into(),
                limit: 5_000_000,
                due_day: 22,
                statement_day: Some(1),
                apr_bps: 0,
                opening_balance: 300_000,
                opening_date: d(12, 1),
                opening_billed: None,
            })
            .unwrap();
        let fund = data.add_savings("Savings", 0).unwrap();
        data.add_transaction(TxInput { account: Some(card), ..tx(TxKind::CardPayment, 300_000, d(12, 10), Some(id)) })
            .unwrap();
        data.add_transaction(TxInput { account: Some(fund), ..tx(TxKind::SavingsDeposit, 200_000, d(12, 11), Some(id)) })
            .unwrap();
        data.add_transaction(TxInput { account: Some(fund), ..tx(TxKind::SavingsWithdrawal, 50_000, d(12, 12), Some(id)) })
            .unwrap();
        // A credit-card purchase never touches debit, even if both are given.
        let both = data
            .add_transaction(TxInput { account: Some(card), ..tx(TxKind::Expense, 80_000, d(12, 12), Some(id)) })
            .unwrap();
        assert_eq!(data.transactions.iter().find(|t| t.id == both).unwrap().debit, None);
        let acct = data.debit_account(id).unwrap().clone();
        assert_eq!(debit_balance_on(&data, &acct, d(12, 12)), 1_000_000 - 300_000 - 200_000 + 50_000);
    }

    #[test]
    fn updating_the_balance_absorbs_what_came_before() {
        let (mut data, id) = setup(vec![15]);
        data.add_transaction(tx(TxKind::Expense, 100_000, d(12, 20), Some(id))).unwrap();
        data.set_debit_balance(id, 4_500_000, d(12, 20)).unwrap();
        // Same-day purchase entered after the update still counts.
        data.add_transaction(tx(TxKind::Expense, 20_000, d(12, 20), Some(id))).unwrap();
        // An old purchase entered late is assumed to be in the bank balance already.
        data.add_transaction(tx(TxKind::Expense, 70_000, d(12, 5), Some(id))).unwrap();
        let acct = data.debit_account(id).unwrap().clone();
        assert_eq!(debit_balance_on(&data, &acct, d(12, 20)), 4_480_000);
        // The month's report still shows the Dec 15 salary and every purchase.
        let s = debit_status(&data, &acct, d(12, 20), YearMonth::new(2026, 12));
        assert_eq!((s.month_in, s.month_out), (4_000_000, 190_000));
        // Next payday adds the salary again.
        assert_eq!(debit_balance_on(&data, &acct, NaiveDate::from_ymd_opt(2027, 1, 15).unwrap()), 8_480_000);
    }

    #[test]
    fn salary_goes_to_one_account_and_removal_turns_to_cash() {
        let (mut data, first) = setup(vec![15, 30]);
        let second = data.add_debit(DebitInput { name: "GCash".into(), paydays: vec![10], kind: crate::debit::AccountKind::Bank }, 0, d(12, 1)).unwrap();
        assert!(data.debit_account(first).unwrap().paydays.is_empty());
        assert_eq!(data.payday_account().map(|a| a.id), Some(second));
        assert_eq!(
            data.add_debit(DebitInput { name: "gcash".into(), paydays: vec![], kind: crate::debit::AccountKind::Bank }, 0, d(12, 1)),
            Err(DataError::DuplicateName)
        );
        assert_eq!(
            data.update_debit(first, DebitInput { name: "BPI Debit".into(), paydays: vec![1, 2, 3], kind: crate::debit::AccountKind::Bank }),
            Err(DataError::InvalidDay)
        );
        let t = data.add_transaction(tx(TxKind::Expense, 5_000, d(12, 2), Some(first))).unwrap();
        data.delete_debit(first).unwrap();
        assert_eq!(data.transactions.iter().find(|x| x.id == t).unwrap().debit, None);
        assert_eq!(data.add_transaction(tx(TxKind::Expense, 5_000, d(12, 2), Some(first))), Err(DataError::MissingDebit));
    }
}
