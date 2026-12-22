//! The wallet on the Cards page: the accounts in one row (debit cards, credit
//! cards, pay later, security deposits, then loans), each with its own card
//! colour, and the transactions that touched each one. Savings are piggy banks
//! on their own page (`piggy_banks`). Savings and security deposits at the same
//! bank as a debit card are also listed inside that card (`inside_card`).

use crate::card_design::{CardDesign, card_design};
use crate::model::{AppData, DataError, Transaction};

/// How many card colours there are (the `finish-0..` classes in the CSS).
pub const WALLET_COLORS: u8 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WalletKind {
    Debit,
    Credit,
    /// Buy now, pay later.
    PayLater,
    Savings,
    /// Held by the bank for a secured credit card.
    Deposit,
    Loan,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WalletEntry {
    pub id: u64,
    pub kind: WalletKind,
    pub name: String,
    pub color: u8,
    /// The bank's real card, when Runway has it and the user didn't pick a
    /// plain colour.
    pub design: Option<CardDesign>,
}

/// The cards in the wallet row, in order: debit cards, credit cards, pay
/// later, security deposits, then loans.
pub fn wallet(data: &AppData) -> Vec<WalletEntry> {
    all_accounts(data).into_iter().filter(|e| e.kind != WalletKind::Savings && data.bank_card(e.id).is_none()).collect()
}

/// Every savings account, for the Savings page, including those that are also
/// shown inside a debit card. Security deposits aren't savings.
pub fn piggy_banks(data: &AppData) -> Vec<WalletEntry> {
    all_accounts(data).into_iter().filter(|e| e.kind == WalletKind::Savings).collect()
}

/// The savings, then security deposits, shown inside a debit card.
pub fn inside_card(data: &AppData, debit: u64) -> Vec<WalletEntry> {
    all_accounts(data).into_iter().filter(|e| data.bank_card(e.id) == Some(debit)).collect()
}

/// Every account, with those shown inside a debit card.
pub fn all_accounts(data: &AppData) -> Vec<WalletEntry> {
    let entry = |id, kind, name: &str, color: Option<u8>| WalletEntry {
        id,
        kind,
        name: name.to_string(),
        color: color.unwrap_or(0),
        design: None,
    };
    let card = |id, kind, name: &str, color, plain: bool| WalletEntry {
        design: card_design(name, kind).filter(|_| !plain),
        ..entry(id, kind, name, color)
    };
    let debit = data.debit_accounts.iter().map(|a| card(a.id, WalletKind::Debit, &a.name, a.color_slot, a.plain_card));
    let credit = |later: bool, kind| {
        data.cards.iter().filter(move |c| c.pay_later == later).map(move |c| card(c.id, kind, &c.name, c.color_slot, c.plain_card))
    };
    let savings = |held: bool, kind| {
        data.savings.iter().filter(move |s| s.security_deposit == held).map(move |s| entry(s.id, kind, &s.name, s.color_slot))
    };
    debit
        .chain(credit(false, WalletKind::Credit))
        .chain(credit(true, WalletKind::PayLater))
        .chain(savings(false, WalletKind::Savings))
        .chain(savings(true, WalletKind::Deposit))
        .chain(data.loans.iter().map(|l| entry(l.id, WalletKind::Loan, &l.name, l.color_slot)))
        .collect()
}

/// Transactions that used this account (as the card, savings account or
/// debit card involved), newest first.
pub fn account_transactions(data: &AppData, id: u64) -> Vec<&Transaction> {
    let mut txs: Vec<&Transaction> = data
        .transactions
        .iter()
        .filter(|t| t.account == Some(id) || t.debit == Some(id))
        .collect();
    txs.sort_by(|a, b| b.date.cmp(&a.date).then(b.id.cmp(&a.id)));
    txs
}

impl AppData {
    fn color_slots_mut(&mut self) -> impl Iterator<Item = (u64, &mut Option<u8>)> {
        let debit = self.debit_accounts.iter_mut().map(|a| (a.id, &mut a.color_slot));
        let credit = self.cards.iter_mut().map(|c| (c.id, &mut c.color_slot));
        let savings = self.savings.iter_mut().map(|s| (s.id, &mut s.color_slot));
        let loans = self.loans.iter_mut().map(|l| (l.id, &mut l.color_slot));
        debit.chain(credit).chain(savings).chain(loans)
    }

    /// Gives every account without a colour the least-used one, in wallet
    /// order. Deterministic, so two devices fill old data the same way.
    pub(crate) fn assign_wallet_colors(&mut self) {
        let mut used = [0usize; WALLET_COLORS as usize];
        for (_, slot) in self.color_slots_mut() {
            if let Some(c) = *slot {
                used[(c % WALLET_COLORS) as usize] += 1;
            }
        }
        for (_, slot) in self.color_slots_mut() {
            if slot.is_none() {
                let pick = (0..WALLET_COLORS as usize).min_by_key(|&i| (used[i], i)).unwrap_or(0);
                used[pick] += 1;
                *slot = Some(pick as u8);
            }
        }
    }

    pub fn set_account_color(&mut self, id: u64, color: u8) -> Result<(), DataError> {
        if color >= WALLET_COLORS {
            return Err(DataError::InvalidAmount);
        }
        let (_, slot) = self.color_slots_mut().find(|(a, _)| *a == id).ok_or(DataError::NotFound)?;
        *slot = Some(color);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::debit::DebitInput;
    use crate::model::{AppData, CardInput, DataError, TxInput, TxKind};
    use chrono::NaiveDate;

    fn d(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
    }

    fn card(data: &mut AppData, name: &str) -> u64 {
        data.add_card(CardInput {
            name: name.into(),
            limit: 5_000_000,
            due_day: 15,
            statement_day: None,
            apr_bps: 0,
            opening_balance: 0,
            opening_date: d(1),
            opening_billed: None,
        })
        .unwrap()
    }

    fn debit(data: &mut AppData, name: &str) -> u64 {
        data.add_debit(DebitInput { name: name.into(), paydays: vec![], kind: crate::debit::AccountKind::Bank }, 1_000_000, d(1)).unwrap()
    }

    fn tx(data: &mut AppData, kind: TxKind, day: u32, account: Option<u64>, debit: Option<u64>) -> u64 {
        let cat = data.categories[0].id;
        data.add_transaction(TxInput {
            kind,
            amount: 10_000,
            category_id: cat,
            date: d(day),
            note: String::new(),
            account,
            goal: None,
            debit,
            recipient: None,
        })
        .unwrap()
    }

    #[test]
    fn wallet_lists_debit_then_credit_and_savings_are_piggy_banks() {
        let mut data = AppData::default();
        let visa = card(&mut data, "Visa");
        let fund = data.add_savings("Emergency fund", 0).unwrap();
        let bpi = debit(&mut data, "BPI");
        let order: Vec<(u64, WalletKind)> = wallet(&data).iter().map(|e| (e.id, e.kind)).collect();
        assert_eq!(order, vec![(bpi, WalletKind::Debit), (visa, WalletKind::Credit)]);
        assert_eq!(piggy_banks(&data).iter().map(|e| e.id).collect::<Vec<_>>(), [fund]);
    }

    #[test]
    fn accounts_at_a_debit_cards_bank_are_inside_it() {
        let mut data = AppData::default();
        let (mari, union) = (debit(&mut data, "Maribank Debit"), debit(&mut data, "UnionBank Debit"));
        let held = data.add_savings("UnionBank", 1_950_000).unwrap();
        data.set_security_deposit(held, true).unwrap();
        let banko = data.add_savings("Banko Savings", 0).unwrap();
        let time = data.add_savings("Maribank Time Deposit", 0).unwrap();
        let goal = data.add_savings("UnionBank goals", 0).unwrap();
        let ids = |list: Vec<WalletEntry>| list.iter().map(|e| e.id).collect::<Vec<_>>();
        assert_eq!(ids(wallet(&data)), [mari, union]);
        // Savings are piggy banks wherever they are; a deposit never is.
        assert_eq!(ids(piggy_banks(&data)), [banko, time, goal]);
        assert_eq!(ids(inside_card(&data, mari)), [time]);
        assert_eq!(ids(inside_card(&data, union)), [goal, held]);
        assert_eq!(all_accounts(&data).len(), 6);
        // Without the debit card the deposit is back in the row, and nothing is lost.
        data.delete_debit(union).unwrap();
        assert_eq!(ids(wallet(&data)), [mari, held]);
        assert_eq!(ids(piggy_banks(&data)), [banko, time, goal]);
    }

    #[test]
    fn new_accounts_get_different_colours() {
        let mut data = AppData::default();
        for i in 0..WALLET_COLORS {
            card(&mut data, &format!("Card {i}"));
        }
        let mut colors: Vec<u8> = wallet(&data).iter().map(|e| e.color).collect();
        colors.sort();
        colors.dedup();
        assert_eq!(colors.len(), WALLET_COLORS as usize);
        assert!(colors.iter().all(|c| *c < WALLET_COLORS));
    }

    #[test]
    fn older_accounts_without_a_colour_get_one_on_load() {
        let mut data = AppData::default();
        card(&mut data, "Visa");
        card(&mut data, "Amex");
        for c in &mut data.cards {
            c.color_slot = None;
        }
        let data = data.normalize();
        assert!(data.cards.iter().all(|c| c.color_slot.is_some()));
        assert_ne!(data.cards[0].color_slot, data.cards[1].color_slot);
    }

    #[test]
    fn colour_can_be_changed() {
        let mut data = AppData::default();
        let visa = card(&mut data, "Visa");
        let bpi = debit(&mut data, "BPI");
        data.set_account_color(visa, 5).unwrap();
        data.set_account_color(bpi, 5).unwrap();
        assert!(wallet(&data).iter().all(|e| e.color == 5));
        assert_eq!(data.set_account_color(visa, WALLET_COLORS), Err(DataError::InvalidAmount));
        assert_eq!(data.set_account_color(9_999, 1), Err(DataError::NotFound));
    }

    #[test]
    fn account_transactions_are_the_ones_that_touched_it_newest_first() {
        let mut data = AppData::default();
        let visa = card(&mut data, "Visa");
        let bpi = debit(&mut data, "BPI");
        let fund = data.add_savings("Fund", 0).unwrap();
        let on_card = tx(&mut data, TxKind::Expense, 3, Some(visa), None);
        let paid_card = tx(&mut data, TxKind::CardPayment, 10, Some(visa), Some(bpi));
        let by_debit = tx(&mut data, TxKind::Expense, 5, None, Some(bpi));
        let saved = tx(&mut data, TxKind::SavingsDeposit, 7, Some(fund), Some(bpi));
        let _cash = tx(&mut data, TxKind::Expense, 8, None, None);
        let ids = |id| account_transactions(&data, id).iter().map(|t| t.id).collect::<Vec<_>>();
        assert_eq!(ids(visa), vec![paid_card, on_card]);
        assert_eq!(ids(bpi), vec![paid_card, saved, by_debit]);
        assert_eq!(ids(fund), vec![saved]);
    }
}
