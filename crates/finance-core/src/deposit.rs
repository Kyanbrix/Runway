//! Savings and security deposits at the same bank as a debit card, which shows
//! them inside it (`bank_card`) instead of on cards of their own.
//!
//! A security deposit is money a bank holds for a secured credit card. It
//! lives in `AppData.savings`. Money moves between one and a debit card only at the
//! same bank, and is never income or spending (`TxKind::SavingsDeposit` and
//! `TxKind::SavingsWithdrawal`).

use chrono::NaiveDate;

use crate::import::words;
use crate::model::{AppData, DataError, SavingsAccount, TxInput, TxKind};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepositInput {
    pub name: String,
    /// What the bank holds. `None` keeps the balance as it is.
    pub amount: Option<i64>,
    /// The debit card at the same bank.
    pub debit: Option<u64>,
    /// The day `amount` was paid from that card, to record it. `None`: the
    /// bank held it before Runway.
    pub paid_on: Option<NaiveDate>,
}

/// Which debit card an account belongs with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AtBank {
    /// The one with the same bank in its name, if there is one.
    ByName,
    Card(u64),
    /// None: it gets its own card. Not for a security deposit.
    OwnCard,
}

impl SavingsAccount {
    pub fn at_bank(&self) -> AtBank {
        match self.debit {
            _ if self.own_card => AtBank::OwnCard,
            Some(id) => AtBank::Card(id),
            None => AtBank::ByName,
        }
    }
}

/// The words that tell banks apart: "UnionBank Debit" -> "unionbank".
fn bank_words(name: &str) -> Vec<String> {
    const COMMON: [&str; 14] = [
        "debit", "credit", "card", "bank", "account", "savings", "security", "deposit", "secured", "my", "for", "the",
        "time", "fund",
    ];
    words(name).into_iter().filter(|w| !COMMON.contains(&w.as_str())).collect()
}

impl AppData {
    /// The debit card whose name has the same bank in it.
    pub fn debit_named_like(&self, name: &str) -> Option<u64> {
        let bank = bank_words(name);
        self.debit_accounts.iter().find(|a| bank_words(&a.name).iter().any(|w| bank.contains(w))).map(|a| a.id)
    }

    /// The debit card at the same bank as a savings account or security
    /// deposit: the one chosen for it, else the one with the bank's name.
    pub fn bank_card(&self, savings: u64) -> Option<u64> {
        let a = self.savings_account(savings)?;
        match a.at_bank() {
            AtBank::OwnCard => None,
            AtBank::Card(id) if self.debit_account(id).is_some() => Some(id),
            _ => self.debit_named_like(&a.name),
        }
    }

    /// `bank_card` for a security deposit; `None` for savings, which take
    /// money from any bank.
    pub fn deposit_debit(&self, deposit: u64) -> Option<u64> {
        self.savings_account(deposit).filter(|a| a.security_deposit)?;
        self.bank_card(deposit)
    }

    /// Adds a savings account, or changes one (or turns a deposit into one).
    /// `amount` is its balance now; `None` keeps the balance as it is.
    pub fn save_savings(&mut self, id: Option<u64>, name: &str, amount: Option<i64>, bank: AtBank, today: NaiveDate) -> Result<u64, DataError> {
        if matches!(bank, AtBank::Card(d) if self.debit_account(d).is_none()) {
            return Err(DataError::MissingDebit);
        }
        // All or nothing.
        let mut next = self.clone();
        let id = match id {
            Some(id) => next.update_savings(id, name).map(|_| id)?,
            None => next.add_savings(name, 0)?,
        };
        next.set_security_deposit(id, false)?;
        if let Some(a) = next.savings.iter_mut().find(|a| a.id == id) {
            a.own_card = bank == AtBank::OwnCard;
            a.debit = if let AtBank::Card(d) = bank { Some(d) } else { None };
        }
        if let Some(amount) = amount {
            next.set_savings_balance(id, amount, today)?;
        }
        *self = next;
        Ok(id)
    }

    /// Whether money can move between this savings account and debit card.
    pub(crate) fn same_bank(&self, account: Option<u64>, debit: u64) -> bool {
        !self.is_security_deposit(account) || account.and_then(|a| self.deposit_debit(a)) == Some(debit)
    }

    /// Adds a security deposit, or changes one (or turns savings into one).
    pub fn save_deposit(&mut self, id: Option<u64>, input: DepositInput, today: NaiveDate) -> Result<u64, DataError> {
        if input.debit.is_some_and(|d| self.debit_account(d).is_none()) || (input.paid_on.is_some() && input.debit.is_none()) {
            return Err(DataError::MissingDebit);
        }
        // All or nothing.
        let mut next = self.clone();
        let id = match id {
            Some(id) => next.update_savings(id, &input.name).map(|_| id)?,
            None => next.add_savings(&input.name, 0)?,
        };
        next.set_security_deposit(id, true)?;
        if let Some(a) = next.savings.iter_mut().find(|a| a.id == id) {
            a.debit = input.debit;
        }
        if let (Some(date), Some(amount)) = (input.paid_on, input.amount) {
            next.add_transaction(TxInput {
                kind: TxKind::SavingsDeposit,
                amount,
                category_id: 0,
                date,
                note: String::new(),
                account: Some(id),
                goal: None,
                debit: input.debit,
                recipient: None,
            })?;
        }
        // Set last, so the payment just recorded is in it.
        if let Some(amount) = input.amount {
            next.set_savings_balance(id, amount, today)?;
        }
        *self = next;
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::savings_statuses;
    use crate::analysis::MonthSummary;
    use crate::debit::{AccountKind, DebitInput, debit_balance_on};
    use crate::import::{Choice, choices};
    use crate::month::YearMonth;

    fn d(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
    }

    /// 50,000 at UnionBank and at Maribank.
    fn setup() -> (AppData, u64, u64) {
        let mut data = AppData::default();
        let mut add = |name: &str| {
            let input = DebitInput { name: name.into(), paydays: vec![], kind: AccountKind::Bank };
            data.add_debit(input, 5_000_000, d(1)).unwrap()
        };
        let (mari, union) = (add("Maribank Debit"), add("UnionBank Debit"));
        (data, union, mari)
    }

    fn deposit(debit: Option<u64>, paid_on: Option<NaiveDate>) -> DepositInput {
        DepositInput { name: "Security Deposit - UnionBank".into(), amount: Some(1_000_000), debit, paid_on }
    }

    fn tx(kind: TxKind, account: u64, debit: Option<u64>) -> TxInput {
        TxInput {
            kind,
            amount: 200_000,
            category_id: 0,
            date: d(12),
            note: String::new(),
            account: Some(account),
            goal: None,
            debit,
            recipient: None,
        }
    }

    #[test]
    fn paid_from_the_debit_card_and_returned_to_it() {
        let (mut data, union, _) = setup();
        let id = data.save_deposit(None, deposit(Some(union), Some(d(10))), d(20)).unwrap();
        let figures = |data: &AppData| {
            let s = MonthSummary::compute(data, YearMonth::new(2026, 12), d(20));
            let held = savings_statuses(data, YearMonth::new(2026, 12))[0].balance;
            (debit_balance_on(data, data.debit_account(union).unwrap(), d(20)), held, s.extra_income, s.spent)
        };
        assert_eq!(figures(&data), (4_000_000, 1_000_000, 0, 0));
        // An old one is history: the deposit was set to what the bank holds.
        data.add_transaction(tx(TxKind::SavingsWithdrawal, id, None)).unwrap();
        assert_eq!(figures(&data).1, 1_000_000);
        data.add_transaction(TxInput { date: d(20), ..tx(TxKind::SavingsWithdrawal, id, Some(union)) }).unwrap();
        // Back on the card, and still not income.
        assert_eq!(figures(&data), (4_200_000, 800_000, 0, 0));
    }

    #[test]
    fn held_before_runway_changes_no_balance_until_moved_to_the_card() {
        let (mut data, union, _) = setup();
        let id = data.save_deposit(None, deposit(None, None), d(20)).unwrap();
        assert!(data.transactions.is_empty());
        // Saying later that it came from the card doesn't count it twice.
        assert_eq!(data.save_deposit(Some(id), deposit(Some(union), Some(d(10))), d(20)), Ok(id));
        assert_eq!(savings_statuses(&data, YearMonth::new(2026, 12))[0].balance, 1_000_000);
        assert_eq!(debit_balance_on(&data, data.debit_account(union).unwrap(), d(20)), 4_000_000);
    }

    #[test]
    fn only_the_same_bank() {
        let (mut data, union, mari) = setup();
        // Found by name, then by choice.
        let id = data.save_deposit(None, deposit(None, None), d(20)).unwrap();
        assert_eq!(data.deposit_debit(id), Some(union));
        for kind in [TxKind::SavingsDeposit, TxKind::SavingsWithdrawal] {
            assert_eq!(data.add_transaction(tx(kind, id, Some(mari))), Err(DataError::OtherBank));
            data.add_transaction(tx(kind, id, Some(union))).unwrap();
            data.add_transaction(tx(kind, id, None)).unwrap();
        }
        let offered = |data: &AppData, bank| choices(data, bank, false).iter().any(|(c, _)| *c == Choice::Savings(id));
        assert!(offered(&data, union) && !offered(&data, mari));
        let own = DepositInput { name: "Card deposit".into(), ..deposit(Some(mari), None) };
        data.save_deposit(Some(id), own, d(20)).unwrap();
        assert_eq!(data.deposit_debit(id), Some(mari));
        assert!(!offered(&data, union) && offered(&data, mari));
        // One recorded before can still be edited, but not moved to another bank.
        let old = data.transactions[0].id;
        assert_eq!(data.update_transaction(old, TxInput { amount: 5, ..tx(TxKind::SavingsDeposit, id, Some(union)) }), Ok(()));
        data.update_transaction(old, tx(TxKind::SavingsDeposit, id, Some(mari))).unwrap();
        assert_eq!(data.update_transaction(old, tx(TxKind::SavingsDeposit, id, Some(union))), Err(DataError::OtherBank));
        // Ordinary savings take money from any bank.
        let fund = data.add_savings("Fund", 0).unwrap();
        data.add_transaction(tx(TxKind::SavingsDeposit, fund, Some(union))).unwrap();
        // The card's gone: nothing points at it.
        data.delete_debit(mari).unwrap();
        assert_eq!((data.savings[0].debit, data.deposit_debit(id)), (None, None));
    }

    #[test]
    fn savings_sit_in_the_card_at_their_bank() {
        let (mut data, union, mari) = setup();
        let time = data.save_savings(None, "Maribank Time Deposit", Some(700_000), AtBank::ByName, d(20)).unwrap();
        let banko = data.save_savings(None, "Banko Savings", None, AtBank::ByName, d(20)).unwrap();
        assert_eq!((data.bank_card(time), data.bank_card(banko)), (Some(mari), None));
        // Not a security deposit: any bank's money can go in.
        assert_eq!(data.deposit_debit(time), None);
        data.add_transaction(tx(TxKind::SavingsDeposit, time, Some(union))).unwrap();
        // A card of its own sticks, whatever the name; a chosen card wins too.
        data.save_savings(Some(time), "Maribank Time Deposit", None, AtBank::OwnCard, d(20)).unwrap();
        assert_eq!(data.bank_card(time), None);
        let mut data = data.normalize();
        assert_eq!((data.bank_card(time), data.savings[0].at_bank()), (None, AtBank::OwnCard));
        data.save_savings(Some(banko), "Banko Savings", None, AtBank::Card(union), d(20)).unwrap();
        assert_eq!(data.bank_card(banko), Some(union));
        // The choice survives becoming a deposit and savings again.
        data.set_security_deposit(banko, true).unwrap();
        data.set_security_deposit(banko, false).unwrap();
        assert_eq!(data.savings[1].at_bank(), AtBank::Card(union));
        // A deposit is always at a bank.
        data.set_security_deposit(time, true).unwrap();
        assert_eq!(data.deposit_debit(time), Some(mari));
        // The card's gone: back to a card of its own.
        data.delete_debit(union).unwrap();
        assert_eq!((data.bank_card(banko), data.savings[1].at_bank()), (None, AtBank::ByName));
        // Nothing changes when it can't be saved.
        let before = data.clone();
        assert_eq!(data.save_savings(Some(banko), "Renamed", Some(5), AtBank::Card(union), d(20)), Err(DataError::MissingDebit));
        assert_eq!(data.save_savings(Some(banko), "Renamed", Some(-5), AtBank::ByName, d(20)), Err(DataError::InvalidAmount));
        assert_eq!(data, before);
    }

    #[test]
    fn a_failed_save_changes_nothing() {
        let (mut data, union, _) = setup();
        let before = data.clone();
        let nothing = DepositInput { amount: Some(0), ..deposit(Some(union), Some(d(10))) };
        assert_eq!(data.save_deposit(None, nothing, d(20)), Err(DataError::InvalidAmount));
        assert_eq!(data.save_deposit(None, deposit(None, Some(d(10))), d(20)), Err(DataError::MissingDebit));
        assert_eq!(data, before);
    }

    #[test]
    fn the_card_follows_a_renumbering_sync() {
        let (base, ..) = setup();
        let (mut phone, mut laptop) = (base.clone(), base.clone());
        let bank = |name: &str| DebitInput { name: name.into(), paydays: vec![], kind: AccountKind::Bank };
        phone.add_debit(bank("BDO"), 0, d(2)).unwrap();
        let bpi = laptop.add_debit(bank("BPI"), 0, d(2)).unwrap();
        laptop.save_deposit(None, DepositInput { name: "Card deposit".into(), ..deposit(Some(bpi), None) }, d(20)).unwrap();
        laptop.save_savings(None, "Rainy day", None, AtBank::Card(bpi), d(20)).unwrap();
        let merged = crate::sync::merge(Some(&base), &laptop, &phone);
        for a in &merged.savings {
            let card = merged.bank_card(a.id).and_then(|id| merged.debit_account(id)).unwrap();
            assert_eq!(card.name, "BPI");
        }
        assert_eq!(merged.savings.len(), 2);
    }
}
