//! The wallet on the Cards & savings page: every account in one row (debit
//! cards, then credit cards, then savings), each with its own card colour, and
//! the transactions that touched each one.

use crate::model::{AppData, DataError, Transaction};

/// How many card colours there are (the `finish-0..` classes in the CSS).
pub const WALLET_COLORS: u8 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WalletKind {
    Debit,
    Credit,
    Savings,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WalletEntry {
    pub id: u64,
    pub kind: WalletKind,
    pub name: String,
    pub color: u8,
}

/// Every account in wallet order: debit cards, credit cards, then savings.
pub fn wallet(data: &AppData) -> Vec<WalletEntry> {
    let entry = |id, kind, name: &str, color: Option<u8>| WalletEntry {
        id,
        kind,
        name: name.to_string(),
        color: color.unwrap_or(0),
    };
    let debit = data.debit_accounts.iter().map(|a| entry(a.id, WalletKind::Debit, &a.name, a.color_slot));
    let credit = data.cards.iter().map(|c| entry(c.id, WalletKind::Credit, &c.name, c.color_slot));
    let savings = data.savings.iter().map(|s| entry(s.id, WalletKind::Savings, &s.name, s.color_slot));
    debit.chain(credit).chain(savings).collect()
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
        debit.chain(credit).chain(savings)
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
    fn wallet_lists_debit_then_credit_then_savings() {
        let mut data = AppData::default();
        let visa = card(&mut data, "Visa");
        let fund = data.add_savings("Emergency fund", 0).unwrap();
        let bpi = debit(&mut data, "BPI");
        let order: Vec<(u64, WalletKind)> = wallet(&data).iter().map(|e| (e.id, e.kind)).collect();
        assert_eq!(order, vec![(bpi, WalletKind::Debit), (visa, WalletKind::Credit), (fund, WalletKind::Savings)]);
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
