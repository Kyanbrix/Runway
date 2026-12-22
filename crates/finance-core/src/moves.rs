//! Moving money between your own places: cash, bank accounts and e-wallets.
//! A move is a transfer (never spending). Its optional fee is an ordinary
//! expense linked to the move by `Transaction::fee_of`.

use chrono::NaiveDate;

use crate::model::{AppData, DataError, OTHER_CATEGORY_ID, Transaction, TxInput, TxKind};

/// The note on a move's fee.
const FEE_NOTE: &str = "Transfer fee";

const ATM_NOTE: &str = "ATM withdrawal";
const ATM_FEE_NOTE: &str = "ATM fee";

/// Fields for cash taken out of a debit card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Withdrawal {
    pub from: u64,
    pub amount: i64,
    pub fee: i64,
    pub date: NaiveDate,
    pub note: String,
    /// The spending category it counts in; `None` = not spending yet.
    pub spent: Option<u64>,
}

impl Transaction {
    /// A move to cash that was a withdrawal. A statement also has transfers to
    /// the user's own name there, which only count when they say so.
    pub fn is_withdrawal(&self) -> bool {
        let note = self.note.to_lowercase();
        self.kind == TxKind::Move
            && self.debit.is_some()
            && self.account.is_none()
            && (self.bank_ref.is_none() || note.contains("withdraw") || note.split_whitespace().any(|w| w == "atm"))
    }
}

/// Fields for a new or edited move. `None` means cash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoveInput {
    pub from: Option<u64>,
    pub to: Option<u64>,
    pub amount: i64,
    /// Fee charged for the move, in cents; 0 for none.
    pub fee: i64,
    pub date: NaiveDate,
    pub note: String,
}

impl MoveInput {
    /// A move given as a plain transaction (`debit` = from, `account` = to).
    pub(crate) fn from_tx(input: TxInput, fee: i64) -> Self {
        MoveInput { from: input.debit, to: input.account, amount: input.amount, fee, date: input.date, note: input.note }
    }
}

impl AppData {
    fn check_move(&self, input: &MoveInput) -> Result<(), DataError> {
        if input.amount <= 0 || input.fee < 0 {
            return Err(DataError::InvalidAmount);
        }
        if input.from == input.to {
            return Err(DataError::SameAccount);
        }
        if [input.from, input.to].into_iter().flatten().any(|id| self.debit_account(id).is_none()) {
            return Err(DataError::MissingDebit);
        }
        Ok(())
    }

    /// Records a move, and its fee as spending from the same place.
    pub fn record_move(&mut self, input: MoveInput) -> Result<u64, DataError> {
        self.check_move(&input)?;
        let id = self.take_id();
        self.transactions.push(Transaction {
            id,
            kind: TxKind::Move,
            amount: input.amount,
            category_id: OTHER_CATEGORY_ID,
            date: input.date,
            note: input.note.trim().to_string(),
            account: input.to,
            goal: None,
            subscription: None,
            debit: input.from,
            recipient: None,
            fee_of: None,
            installment: None,
            installment_part: None,
            bank_ref: None,
        });
        self.set_fee(id, &input);
        Ok(id)
    }

    /// Changes a move (or turns another transaction into one), adding,
    /// updating or removing its fee to match.
    pub fn update_move(&mut self, id: u64, input: MoveInput) -> Result<(), DataError> {
        self.check_move(&input)?;
        let tx = self.transactions.iter_mut().find(|t| t.id == id).ok_or(DataError::NotFound)?;
        if tx.kind != TxKind::Move {
            tx.kind = TxKind::Move;
            tx.category_id = OTHER_CATEGORY_ID;
            tx.goal = None;
            tx.subscription = None;
            tx.recipient = None;
            tx.fee_of = None;
        }
        tx.amount = input.amount;
        tx.date = input.date;
        tx.note = input.note.trim().to_string();
        tx.debit = input.from;
        tx.account = input.to;
        self.set_fee(id, &input);
        Ok(())
    }

    /// Records cash taken out of a debit card, or changes a transaction into
    /// that. `spent` counts it all as spending now; otherwise it's a move to
    /// cash, and what it buys is recorded as cash expenses.
    pub fn save_withdrawal(&mut self, id: Option<u64>, input: Withdrawal) -> Result<u64, DataError> {
        let mut next = self.clone();
        let mv = MoveInput { from: Some(input.from), to: None, amount: input.amount, fee: input.fee, date: input.date, note: input.note };
        let id = match id {
            Some(id) => next.update_move(id, mv.clone()).map(|_| id)?,
            None => next.record_move(mv.clone())?,
        };
        for fee in next.transactions.iter_mut().filter(|t| t.fee_of == Some(id) && t.note == FEE_NOTE) {
            fee.note = ATM_FEE_NOTE.into();
        }
        if let Some(category_id) = input.spent {
            let note = if mv.note.trim().is_empty() { ATM_NOTE.into() } else { mv.note };
            next.update_transaction(id, TxInput {
                kind: TxKind::Expense,
                amount: mv.amount,
                category_id,
                date: mv.date,
                note,
                account: None,
                goal: None,
                debit: mv.from,
                recipient: None,
            })?;
        }
        *self = next;
        Ok(id)
    }

    /// The fee recorded for a move, 0 if none.
    pub fn move_fee(&self, id: u64) -> i64 {
        self.transactions.iter().filter(|t| t.fee_of == Some(id)).map(|t| t.amount).sum()
    }

    /// Makes the move's fee expense match `input.fee` (0 removes it).
    fn set_fee(&mut self, move_id: u64, input: &MoveInput) {
        if input.fee == 0 {
            self.transactions.retain(|t| t.fee_of != Some(move_id));
            return;
        }
        if let Some(fee) = self.transactions.iter_mut().find(|t| t.fee_of == Some(move_id)) {
            // Always spending from where the money left, whatever edits it had.
            fee.kind = TxKind::Expense;
            fee.account = None;
            fee.amount = input.fee;
            fee.date = input.date;
            fee.debit = input.from;
            return;
        }
        let category_id = self.fee_category();
        let id = self.take_id();
        self.transactions.push(Transaction {
            id,
            kind: TxKind::Expense,
            amount: input.fee,
            category_id,
            date: input.date,
            note: FEE_NOTE.into(),
            account: None,
            goal: None,
            subscription: None,
            debit: input.from,
            recipient: None,
            fee_of: Some(move_id),
            installment: None,
            installment_part: None,
            bank_ref: None,
        });
    }

    /// Category for a new fee: the latest fee's, else "Bills & utilities",
    /// else Other.
    pub(crate) fn fee_category(&self) -> u64 {
        self.transactions
            .iter()
            .filter(|t| t.fee_of.is_some() && self.category(t.category_id).is_some())
            .max_by_key(|t| (t.date, t.id))
            .map(|t| t.category_id)
            .or_else(|| {
                self.categories.iter().find(|c| c.name.eq_ignore_ascii_case("Bills & utilities")).map(|c| c.id)
            })
            .unwrap_or(OTHER_CATEGORY_ID)
    }

    /// Puts back what `delete_transaction` removed (Undo). Anything that
    /// changed meanwhile, like a removed account, is repaired the same way as
    /// on load.
    pub fn restore_transactions(&mut self, removed: Vec<Transaction>) {
        self.transactions.extend(removed);
        *self = std::mem::take(self).normalize();
    }

    /// Moves left going from a place to itself (after an account was
    /// removed) mean nothing: remove them, keeping their fees as plain spending.
    pub(crate) fn drop_empty_moves(&mut self) {
        let empty: Vec<u64> =
            self.transactions.iter().filter(|t| t.kind == TxKind::Move && t.debit == t.account).map(|t| t.id).collect();
        if empty.is_empty() {
            return;
        }
        self.transactions.retain(|t| !empty.contains(&t.id));
        for t in self.transactions.iter_mut().filter(|t| t.fee_of.is_some_and(|m| empty.contains(&m))) {
            t.fee_of = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::MonthSummary;
    use crate::debit::{AccountKind, DebitInput, debit_balance_on};
    use crate::model::{DataError, TxKind};
    use crate::month::YearMonth;

    fn d(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
    }

    fn mv(from: Option<u64>, to: Option<u64>, amount: i64, fee: i64) -> MoveInput {
        MoveInput { from, to, amount, fee, date: d(10), note: String::new() }
    }

    /// Default categories, BPI (bank, 10,000) and GCash (e-wallet, 0), as of Dec 1.
    fn setup() -> (AppData, u64, u64) {
        let mut data = AppData::default().normalize();
        let bpi = data
            .add_debit(DebitInput { name: "BPI".into(), paydays: vec![], kind: AccountKind::Bank }, 1_000_000, d(1))
            .unwrap();
        let gcash = data
            .add_debit(DebitInput { name: "GCash".into(), paydays: vec![], kind: AccountKind::EWallet }, 0, d(1))
            .unwrap();
        (data, bpi, gcash)
    }

    fn balance(data: &AppData, id: u64) -> i64 {
        debit_balance_on(data, data.debit_account(id).unwrap(), d(20))
    }

    fn spent(data: &AppData) -> i64 {
        MonthSummary::compute(data, YearMonth::new(2026, 12), d(20)).spent
    }

    fn fees(data: &AppData) -> Vec<&crate::model::Transaction> {
        data.transactions.iter().filter(|t| t.fee_of.is_some()).collect()
    }

    #[test]
    fn move_between_accounts_updates_both_balances() {
        let (mut data, bpi, gcash) = setup();
        let id = data.record_move(mv(Some(bpi), Some(gcash), 200_000, 0)).unwrap();
        let t = data.transactions.iter().find(|t| t.id == id).unwrap();
        assert_eq!((t.kind, t.debit, t.account), (TxKind::Move, Some(bpi), Some(gcash)));
        assert!(TxKind::Move.is_transfer());
        assert_eq!(balance(&data, bpi), 800_000);
        assert_eq!(balance(&data, gcash), 200_000);
        assert_eq!(spent(&data), 0);
        assert!(fees(&data).is_empty());
    }

    #[test]
    fn cash_moves_and_same_place_refused() {
        let (mut data, bpi, gcash) = setup();
        data.record_move(mv(None, Some(gcash), 50_000, 0)).unwrap();
        data.record_move(mv(Some(bpi), None, 30_000, 0)).unwrap();
        assert_eq!(balance(&data, gcash), 50_000);
        assert_eq!(balance(&data, bpi), 970_000);
        assert_eq!(data.record_move(mv(None, None, 1, 0)), Err(DataError::SameAccount));
        assert_eq!(data.record_move(mv(Some(bpi), Some(bpi), 1, 0)), Err(DataError::SameAccount));
        assert_eq!(data.record_move(mv(Some(9_999), Some(bpi), 1, 0)), Err(DataError::MissingDebit));
        assert_eq!(data.record_move(mv(Some(bpi), Some(gcash), 0, 0)), Err(DataError::InvalidAmount));
        assert_eq!(data.record_move(mv(Some(bpi), Some(gcash), 1, -5)), Err(DataError::InvalidAmount));
    }

    #[test]
    fn fee_is_an_expense_from_the_source() {
        let (mut data, bpi, gcash) = setup();
        let id = data.record_move(mv(Some(bpi), Some(gcash), 200_000, 1_500)).unwrap();
        let fee = fees(&data)[0].clone();
        assert_eq!((fee.kind, fee.amount, fee.fee_of, fee.debit, fee.date), (TxKind::Expense, 1_500, Some(id), Some(bpi), d(10)));
        assert_eq!(fee.note, "Transfer fee");
        assert_eq!(data.category(fee.category_id).unwrap().name, "Bills & utilities");
        assert_eq!(data.move_fee(id), 1_500);
        assert_eq!(balance(&data, bpi), 1_000_000 - 200_000 - 1_500);
        assert_eq!(balance(&data, gcash), 200_000);
        assert_eq!(spent(&data), 1_500);
    }

    #[test]
    fn update_move_syncs_the_fee() {
        let (mut data, bpi, gcash) = setup();
        let id = data.record_move(mv(Some(bpi), Some(gcash), 200_000, 1_500)).unwrap();
        data.update_move(id, mv(Some(bpi), Some(gcash), 200_000, 0)).unwrap();
        assert!(fees(&data).is_empty());
        data.update_move(id, mv(Some(bpi), Some(gcash), 200_000, 2_000)).unwrap();
        assert_eq!(data.move_fee(id), 2_000);
        // The user recategorises the fee; later edits keep that category.
        let other = crate::model::OTHER_CATEGORY_ID;
        let fee_id = fees(&data)[0].id;
        data.transactions.iter_mut().find(|t| t.id == fee_id).unwrap().category_id = other;
        data.update_move(id, MoveInput { from: Some(gcash), to: None, date: d(12), ..mv(None, None, 100_000, 2_500) })
            .unwrap();
        let fee = fees(&data)[0].clone();
        assert_eq!((fee.id, fee.amount, fee.category_id, fee.debit, fee.date), (fee_id, 2_500, other, Some(gcash), d(12)));
        // A new fee follows the category of the latest fee.
        let second = data.record_move(mv(Some(bpi), Some(gcash), 1_000, 100)).unwrap();
        assert_eq!(fees(&data).iter().find(|f| f.fee_of == Some(second)).unwrap().category_id, other);
        // update_move refuses anything that isn't a move.
        let income = data
            .add_transaction(crate::model::TxInput {
                kind: TxKind::Income,
                amount: 1,
                category_id: 0,
                date: d(3),
                note: String::new(),
                account: None,
                goal: None,
                debit: None,
                recipient: None,
            })
            .unwrap();
        // Editing another kind of transaction into a move converts it.
        data.update_move(income, mv(Some(bpi), None, 1, 0)).unwrap();
        assert_eq!(data.transactions.iter().find(|t| t.id == income).unwrap().kind, TxKind::Move);
        assert_eq!(data.update_move(9_999, mv(Some(bpi), None, 1, 0)), Err(DataError::NotFound));
    }

    fn expense(data: &AppData, debit: Option<u64>, account: Option<u64>) -> crate::model::TxInput {
        let category_id = data.categories[0].id;
        crate::model::TxInput {
            kind: TxKind::Expense,
            amount: 1_500,
            category_id,
            date: d(10),
            note: "Transfer fee".into(),
            account,
            goal: None,
            debit,
            recipient: None,
        }
    }

    #[test]
    fn move_turned_into_expense_unlinks_its_fee() {
        let (mut data, bpi, gcash) = setup();
        let id = data.record_move(mv(Some(bpi), Some(gcash), 200_000, 1_500)).unwrap();
        let input = expense(&data, Some(bpi), None);
        data.update_transaction(id, input).unwrap();
        assert!(fees(&data).is_empty());
        assert_eq!(data.transactions.len(), 2);
        assert_eq!(data.delete_transaction(id).len(), 1);
    }

    #[test]
    fn fee_turned_into_a_move_or_income_stops_being_a_fee() {
        let (mut data, bpi, gcash) = setup();
        let id = data.record_move(mv(Some(bpi), Some(gcash), 200_000, 1_500)).unwrap();
        let fee_id = fees(&data)[0].id;
        data.update_move(fee_id, mv(Some(gcash), Some(bpi), 100, 0)).unwrap();
        let t = data.transactions.iter().find(|t| t.id == fee_id).unwrap();
        assert_eq!((t.kind, t.fee_of), (TxKind::Move, None));
        assert_eq!(data.move_fee(id), 0);

        let id = data.record_move(mv(Some(bpi), Some(gcash), 200_000, 1_500)).unwrap();
        let fee_id = fees(&data)[0].id;
        let income = crate::model::TxInput { kind: TxKind::Income, ..expense(&data, Some(bpi), None) };
        data.update_transaction(fee_id, income).unwrap();
        assert_eq!(data.move_fee(id), 0);
        assert!(fees(&data).is_empty());
    }

    #[test]
    fn editing_a_move_puts_its_fee_back_on_the_source() {
        let (mut data, bpi, gcash) = setup();
        let visa = data
            .add_card(crate::model::CardInput {
                name: "Visa".into(),
                limit: 5_000_000,
                due_day: 22,
                statement_day: Some(1),
                apr_bps: 0,
                opening_balance: 0,
                opening_date: d(1),
                opening_billed: None,
            })
            .unwrap();
        let id = data.record_move(mv(Some(bpi), Some(gcash), 200_000, 1_500)).unwrap();
        let fee_id = fees(&data)[0].id;
        let on_card = expense(&data, None, Some(visa));
        data.update_transaction(fee_id, on_card).unwrap();
        data.update_move(id, mv(Some(bpi), Some(gcash), 200_000, 2_000)).unwrap();
        let fee = fees(&data)[0].clone();
        assert_eq!((fee.kind, fee.account, fee.debit, fee.amount), (TxKind::Expense, None, Some(bpi), 2_000));
    }

    #[test]
    fn delete_move_returns_move_and_fee() {
        let (mut data, bpi, gcash) = setup();
        let id = data.record_move(mv(Some(bpi), Some(gcash), 200_000, 1_500)).unwrap();
        let removed = data.delete_transaction(id);
        assert_eq!(removed.len(), 2);
        assert!(removed.iter().any(|t| t.id == id));
        assert!(removed.iter().any(|t| t.fee_of == Some(id)));
        assert!(data.transactions.is_empty());
        assert!(data.delete_transaction(id).is_empty());
    }

    #[test]
    fn removing_an_account_turns_its_moves_into_cash() {
        let (mut data, bpi, gcash) = setup();
        let into = data.record_move(mv(Some(bpi), Some(gcash), 10_000, 0)).unwrap();
        let cash_in = data.record_move(mv(None, Some(gcash), 5_000, 100)).unwrap();
        data.delete_debit(gcash).unwrap();
        let t = data.transactions.iter().find(|t| t.id == into).unwrap();
        assert_eq!((t.debit, t.account), (Some(bpi), None));
        // Cash -> GCash became cash -> cash: the move goes, its fee stays as cash spending.
        assert!(data.transactions.iter().all(|t| t.id != cash_in));
        assert!(data.transactions.iter().any(|t| t.note == "Transfer fee" && t.fee_of.is_none()));
    }

    #[test]
    fn normalize_unlinks_orphan_fees_and_fixes_moves() {
        let (mut data, bpi, gcash) = setup();
        let id = data.record_move(mv(Some(bpi), Some(gcash), 10_000, 100)).unwrap();
        data.transactions.retain(|t| t.id != id);
        data.debit_accounts.retain(|a| a.id != gcash);
        let kept = data.record_move(mv(Some(bpi), None, 1, 0)).unwrap();
        data.transactions.iter_mut().find(|t| t.id == kept).unwrap().account = Some(gcash);
        let data = data.normalize();
        assert!(fees(&data).is_empty());
        assert_eq!(data.transactions.iter().find(|t| t.id == kept).unwrap().account, None);
    }

    #[test]
    fn restoring_after_the_account_went_repairs_the_move() {
        let (mut data, bpi, gcash) = setup();
        let id = data.record_move(mv(None, Some(gcash), 10_000, 100)).unwrap();
        let into = data.record_move(mv(Some(bpi), Some(gcash), 5_000, 0)).unwrap();
        let removed: Vec<_> = [id, into].into_iter().flat_map(|i| data.delete_transaction(i)).collect();
        data.delete_debit(gcash).unwrap();
        data.restore_transactions(removed);
        // Cash -> GCash is now cash -> cash: gone, its fee kept as spending.
        assert!(data.transactions.iter().all(|t| t.id != id));
        assert!(data.transactions.iter().any(|t| t.note == "Transfer fee" && t.fee_of.is_none()));
        let t = data.transactions.iter().find(|t| t.id == into).unwrap();
        assert_eq!((t.debit, t.account), (Some(bpi), None));
    }

    #[test]
    fn old_debit_accounts_are_banks() {
        let json = r#"{"id":5,"name":"BPI","balance":0,"balance_date":"2026-12-01"}"#;
        let a: crate::debit::DebitAccount = serde_json::from_str(json).unwrap();
        assert_eq!(a.kind, AccountKind::Bank);
    }

    #[test]
    fn a_withdrawal_is_spending_or_a_move_to_cash() {
        let (mut data, bpi, _) = setup();
        let food = data.categories.iter().find(|c| c.id != OTHER_CATEGORY_ID).unwrap().id;
        let start = balance(&data, bpi);
        let spent = |data: &AppData| MonthSummary::compute(data, YearMonth::new(2026, 12), d(20)).spent;
        let input = |spent| Withdrawal { from: bpi, amount: 200_000, fee: 1_800, date: d(10), note: String::new(), spent };
        let id = data.save_withdrawal(None, input(Some(food))).unwrap();
        let get = |data: &AppData| data.transactions.iter().find(|t| t.id == id).unwrap().clone();
        let t = get(&data);
        assert_eq!((t.kind, t.category_id, t.debit, t.note.as_str()), (TxKind::Expense, food, Some(bpi), "ATM withdrawal"));
        assert_eq!((spent(&data), balance(&data, bpi)), (201_800, start - 201_800));
        assert!(data.transactions.iter().any(|t| t.note == "ATM fee" && t.amount == 1_800 && t.fee_of.is_none()));
        // Changed to "I'll add what I buy": only fees are spending, the balance is the same.
        data.save_withdrawal(Some(id), Withdrawal { fee: 0, ..input(None) }).unwrap();
        assert!(get(&data).is_withdrawal());
        assert_eq!((spent(&data), balance(&data, bpi)), (1_800, start - 201_800));
        data.save_withdrawal(Some(id), Withdrawal { fee: 0, ..input(Some(food)) }).unwrap();
        assert_eq!((spent(&data), balance(&data, bpi)), (201_800, start - 201_800));
        // Nothing half-saved.
        let before = data.clone();
        assert!(data.save_withdrawal(None, Withdrawal { from: 999, ..input(None) }).is_err());
        assert!(data.save_withdrawal(None, Withdrawal { amount: 0, ..input(Some(food)) }).is_err());
        assert_eq!(data, before);
        // A bank transfer to one's own name isn't an ATM.
        let id = data.record_move(mv(Some(bpi), None, 100, 0)).unwrap();
        let t = data.transactions.iter_mut().find(|t| t.id == id).unwrap();
        t.bank_ref = Some("r".into());
        t.note = "Sent to JUAN DELA CRUZ BGB".into();
        assert!(!t.is_withdrawal());
        t.note = "OFF-US ATM WITHDRAWAL".into();
        assert!(t.is_withdrawal());
    }
}
