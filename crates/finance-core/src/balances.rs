//! Whether transactions change balances. By default they do, from when a
//! balance was last set: ones dated earlier are history. A switch in Settings
//! keeps balances as typed instead (`Settings::balances_fixed_from`).

use chrono::NaiveDate;

use crate::accounts::savings_balance;
use crate::debit::debit_balance_on;
use crate::model::{AppData, DataError, Transaction};

impl AppData {
    pub fn balances_fixed(&self) -> bool {
        self.settings.balances_fixed_from.is_some()
    }

    /// Which of these accounts had their balance set after `date`, and when:
    /// a transaction dated then is history and doesn't change them.
    pub fn balances_set_after(&self, date: NaiveDate, accounts: &[u64]) -> Vec<(String, NaiveDate)> {
        let set = |id: u64| {
            let debit = self.debit_account(id).map(|a| (a.name.clone(), a.balance_date));
            let card = || self.card(id).map(|c| (c.name.clone(), c.opening_date));
            let savings = || self.savings_account(id).and_then(|a| Some((a.name.clone(), a.balance_date?)));
            let loan = || self.loan(id).and_then(|l| Some((l.name.clone(), l.added_on?)));
            debit.or_else(card).or_else(savings).or_else(loan)
        };
        accounts.iter().filter_map(|id| set(*id)).filter(|(_, on)| date < *on).collect()
    }

    /// Whether a purchase adds to what's owed on its card. Ones recorded
    /// before balances were fixed still do, so nothing jumps.
    pub(crate) fn adds_to_owed(&self, t: &Transaction) -> bool {
        self.settings.balances_fixed_from.is_none_or(|from| t.id < from)
    }

    /// Fixes balances where they are now, or lets transactions recorded from
    /// now on change them again. No debit or savings balance moves either way.
    pub fn set_balances_fixed(&mut self, fixed: bool, today: NaiveDate) {
        let debits: Vec<_> = self.debit_accounts.iter().map(|a| (a.id, debit_balance_on(self, a, today))).collect();
        let savings: Vec<_> = self.savings.iter().map(|a| (a.id, savings_balance(self, a))).collect();
        for (id, balance) in debits {
            let _ = self.set_debit_balance(id, balance, today);
        }
        for (id, balance) in savings {
            self.anchor_savings(id, balance, today);
        }
        self.settings.balances_fixed_from = fixed.then_some(self.next_id);
    }

    /// Matches a savings account or security deposit to what the bank shows
    /// now. Everything recorded so far, or dated earlier, is in it already.
    pub fn set_savings_balance(&mut self, id: u64, balance: i64, today: NaiveDate) -> Result<(), DataError> {
        if balance < 0 {
            return Err(DataError::InvalidAmount);
        }
        self.savings_account(id).ok_or(DataError::NotFound)?;
        self.anchor_savings(id, balance, today);
        Ok(())
    }

    fn anchor_savings(&mut self, id: u64, balance: i64, today: NaiveDate) {
        let next_id = self.next_id;
        if let Some(a) = self.savings.iter_mut().find(|a| a.id == id) {
            a.opening_balance = balance;
            a.balance_date = Some(today);
            a.balance_from_id = next_id;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::{balance_on, card_status};
    use crate::analysis::MonthSummary;
    use crate::debit::{AccountKind, DebitInput};
    use crate::model::{CardInput, TxInput, TxKind};
    use crate::month::YearMonth;

    fn d(m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, m, day).unwrap()
    }

    fn tx(kind: TxKind, date: NaiveDate, account: Option<u64>, debit: Option<u64>) -> TxInput {
        TxInput { kind, amount: 100_000, category_id: 0, date, note: String::new(), account, goal: None, debit, recipient: None }
    }

    struct Ids {
        bank: u64,
        fund: u64,
        card: u64,
    }

    /// 5,000 in the bank, 2,000 saved and 3,000 owed, all set on Dec 1.
    fn setup() -> (AppData, Ids) {
        let mut data = AppData::default();
        let bank = DebitInput { name: "Bank".into(), paydays: vec![], kind: AccountKind::Bank };
        let bank = data.add_debit(bank, 500_000, d(12, 1)).unwrap();
        let fund = data.add_savings("Fund", 0).unwrap();
        data.set_savings_balance(fund, 200_000, d(12, 1)).unwrap();
        let card = data.add_card(owing(300_000, d(12, 1))).unwrap();
        (data, Ids { bank, fund, card })
    }

    fn owing(opening_balance: i64, opening_date: NaiveDate) -> CardInput {
        CardInput {
            name: "Visa".into(),
            limit: 5_000_000,
            due_day: 20,
            statement_day: Some(10),
            apr_bps: 0,
            opening_balance,
            opening_date,
            opening_billed: None,
        }
    }

    fn balances(data: &AppData, ids: &Ids, today: NaiveDate) -> (i64, i64, i64) {
        (
            debit_balance_on(data, data.debit_account(ids.bank).unwrap(), today),
            savings_balance(data, data.savings_account(ids.fund).unwrap()),
            balance_on(data, data.card(ids.card).unwrap(), today),
        )
    }

    fn everything(data: &mut AppData, ids: &Ids, date: NaiveDate) {
        data.add_transaction(tx(TxKind::Expense, date, None, Some(ids.bank))).unwrap();
        data.add_transaction(tx(TxKind::Expense, date, Some(ids.card), None)).unwrap();
        data.add_transaction(tx(TxKind::Income, date, None, Some(ids.bank))).unwrap();
        data.add_transaction(tx(TxKind::Income, date, None, Some(ids.bank))).unwrap();
        data.add_transaction(tx(TxKind::SavingsDeposit, date, Some(ids.fund), Some(ids.bank))).unwrap();
        data.add_transaction(tx(TxKind::SavingsDeposit, date, Some(ids.fund), None)).unwrap();
    }

    #[test]
    fn fixed_balances_only_change_when_set() {
        let (mut data, ids) = setup();
        let today = d(12, 22);
        // From before: these had changed the balances, and nothing jumps.
        everything(&mut data, &ids, d(12, 5));
        let before = balances(&data, &ids, today);
        assert_eq!(before, (500_000, 400_000, 400_000));
        data.set_balances_fixed(true, today);
        assert_eq!(balances(&data, &ids, today), before);
        // Old, new and same-day entries, and removing one.
        for date in [d(3, 5), d(12, 21), today] {
            everything(&mut data, &ids, date);
        }
        let last = data.transactions.last().unwrap().id;
        data.delete_transaction(last);
        data.delete_transaction(data.transactions[0].id);
        assert_eq!(balances(&data, &ids, today), before);
        // They're all still counted as spending and income.
        let s = MonthSummary::compute(&data, YearMonth::new(2026, 12), today);
        assert_eq!((s.spent, s.extra_income), (500_000, 600_000));
        // The user's own figures.
        data.set_debit_balance(ids.bank, 100, today).unwrap();
        data.set_savings_balance(ids.fund, 200, today).unwrap();
        data.update_card(ids.card, owing(300, today)).unwrap();
        everything(&mut data, &ids, today);
        assert_eq!(balances(&data, &ids, d(12, 25)), (100, 200, 300));
    }

    #[test]
    fn paying_a_card_still_clears_its_bill() {
        let (mut data, ids) = setup();
        data.set_balances_fixed(true, d(12, 11));
        let due = |data: &AppData, today| {
            let s = card_status(data, data.card(ids.card).unwrap(), today, YearMonth::of(today));
            (s.balance, s.overdue.is_some())
        };
        assert_eq!(due(&data, d(12, 21)), (300_000, true));
        data.add_transaction(TxInput { amount: 300_000, ..tx(TxKind::CardPayment, d(12, 15), Some(ids.card), Some(ids.bank)) }).unwrap();
        assert_eq!(due(&data, d(12, 21)), (0, false));
        assert_eq!(balances(&data, &ids, d(12, 21)).0, 500_000);
        // Owed set again the same day a payment was recorded: it's in there.
        data.add_transaction(tx(TxKind::CardPayment, d(12, 22), Some(ids.card), None)).unwrap();
        data.update_card(ids.card, owing(50_000, d(12, 22))).unwrap();
        assert_eq!(due(&data, d(12, 22)).0, 50_000);
        data.add_transaction(tx(TxKind::CardPayment, d(12, 22), Some(ids.card), None)).unwrap();
        data.update_card(ids.card, owing(40_000, d(12, 22))).unwrap();
        assert_eq!(due(&data, d(12, 22)).0, 40_000);
    }

    #[test]
    fn automatic_again_counts_from_then_on() {
        let (mut data, ids) = setup();
        let today = d(12, 22);
        data.set_balances_fixed(true, today);
        everything(&mut data, &ids, today);
        data.set_balances_fixed(false, today);
        let (bank, fund, _) = balances(&data, &ids, today);
        assert_eq!((bank, fund), (500_000, 200_000));
        // Old entries are history; new ones count.
        data.add_transaction(tx(TxKind::SavingsDeposit, d(8, 20), Some(ids.fund), Some(ids.bank))).unwrap();
        assert_eq!(balances(&data, &ids, today).1, 200_000);
        data.add_transaction(tx(TxKind::SavingsDeposit, today, Some(ids.fund), Some(ids.bank))).unwrap();
        let (bank, fund, _) = balances(&data, &ids, today);
        assert_eq!((bank, fund), (400_000, 300_000));
    }

    #[test]
    fn older_files_count_everything_until_fixed() {
        let (mut data, ids) = setup();
        everything(&mut data, &ids, d(3, 1));
        let mut json = serde_json::to_value(&data).unwrap();
        for key in ["balance_date", "balance_from_id"] {
            json["savings"][0].as_object_mut().unwrap().remove(key);
        }
        json["settings"].as_object_mut().unwrap().remove("balances_held_from");
        json["cards"][0].as_object_mut().unwrap().remove("opening_from_id");
        let mut old = serde_json::from_value::<AppData>(json).unwrap().normalize();
        assert!(!old.balances_fixed());
        assert_eq!(balances(&old, &ids, d(12, 22)).1, 400_000);
        old.set_balances_fixed(true, d(12, 22));
        assert_eq!(balances(&old, &ids, d(12, 22)), (500_000, 400_000, 300_000));
    }

    #[test]
    fn balances_frozen_by_default_are_automatic_again() {
        let (mut data, ids) = setup();
        let today = d(12, 22);
        data.set_balances_fixed(true, today);
        let set = balances(&data, &ids, today);
        let mut json = serde_json::to_value(&data).unwrap();
        let settings = json["settings"].as_object_mut().unwrap();
        let from = settings.remove("balances_held_from").unwrap();
        settings.insert("balances_fixed_from".into(), from);
        settings.insert("balances_chosen".into(), true.into());
        let mut data = serde_json::from_value::<AppData>(json).unwrap().normalize();
        assert!(!data.balances_fixed());
        // Nothing jumps, old entries stay history and new ones count.
        assert_eq!(balances(&data, &ids, today), set);
        everything(&mut data, &ids, d(8, 20));
        assert_eq!(balances(&data, &ids, today), set);
        data.add_transaction(tx(TxKind::Expense, today, None, Some(ids.bank))).unwrap();
        assert_eq!(balances(&data, &ids, today).0, set.0 - 100_000);
    }

    #[test]
    fn old_transactions_never_change_a_balance() {
        let (mut data, ids) = setup();
        let today = d(12, 22);
        let later = CardInput { name: "SPayLater".into(), ..owing(150_000, d(12, 1)) };
        let later = data.add_card(later).unwrap();
        data.set_pay_later(later, true).unwrap();
        let loan = crate::loans::LoanInput {
            name: "Maya".into(),
            received: 1_000_000,
            payment: 190_000,
            months: 6,
            first_due: d(10, 31),
            paid_before: 1,
        };
        let loan = data.add_loan(loan, None, d(12, 1)).unwrap();
        let all = |data: &AppData| {
            let left = crate::loans::loan_status(data, data.loan(loan).unwrap(), today).left;
            (balances(data, &ids, today), balance_on(data, data.card(later).unwrap(), today), left)
        };
        let before = all(&data);
        for date in [d(3, 5), d(11, 30)] {
            everything(&mut data, &ids, date);
            for (kind, account) in [
                (TxKind::Expense, later),
                (TxKind::CardPayment, ids.card),
                (TxKind::CardPayment, later),
                (TxKind::SavingsWithdrawal, ids.fund),
                (TxKind::LoanReceived, loan),
                (TxKind::LoanPayment, loan),
            ] {
                let debit = (kind != TxKind::Expense).then_some(ids.bank);
                data.add_transaction(tx(kind, date, Some(account), debit)).unwrap();
            }
        }
        assert_eq!(all(&data), before);
        let set = |date, id| data.balances_set_after(date, &[id]).len();
        for id in [ids.bank, ids.fund, ids.card, later, loan] {
            assert_eq!((set(d(11, 30), id), set(d(12, 1), id)), (1, 0));
        }
        // A statement's row from the day it was set is in it too.
        data.add_transaction(tx(TxKind::Expense, d(12, 1), Some(ids.card), None)).unwrap();
        data.transactions.last_mut().unwrap().bank_ref = Some("r1".into());
        assert_eq!(all(&data), before);
    }

    #[test]
    fn typing_what_is_owed_again_starts_from_there() {
        let (mut data, ids) = setup();
        everything(&mut data, &ids, d(12, 5));
        everything(&mut data, &ids, d(12, 22));
        data.update_card(ids.card, owing(50_000, d(12, 22))).unwrap();
        assert_eq!(balances(&data, &ids, d(12, 22)).2, 50_000);
        everything(&mut data, &ids, d(12, 22));
        assert_eq!(balances(&data, &ids, d(12, 22)).2, 150_000);
    }
}
