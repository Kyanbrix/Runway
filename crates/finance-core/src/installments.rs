//! Credit-card installment plans: a purchase paid off over a number of months,
//! one portion billed on each statement. Runway records each portion as an
//! ordinary expense on the card on its billing date (like a subscription
//! charge), so only that month's portion counts as spending. The unbilled rest
//! still ties up the card's credit (see `accounts::CardStatus::on_installment`).

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::accounts::{first_bill_due, statement_close};
use crate::model::{AppData, DataError, Transaction, TxKind};
use crate::month::YearMonth;

/// Longest plan accepted, in months.
pub const MAX_MONTHS: u8 = 60;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Installment {
    pub id: u64,
    /// The credit card it's billed to. Fixed once the plan exists.
    pub card: u64,
    pub name: String,
    pub category_id: u64,
    /// Price of the item, in cents.
    pub price: i64,
    /// Number of monthly portions, 1..=`MAX_MONTHS`.
    pub months: u8,
    /// Monthly add-on rate in hundredths of a percent (79 = 0.79% a month).
    #[serde(default)]
    pub addon_bps: u32,
    pub bought: NaiveDate,
    /// Month of the due date of the bill that carries portion 1.
    pub first_due: YearMonth,
    /// Portions on bills so far: ones billed before Runway knew about the
    /// plan plus ones Runway recorded. Each portion is recorded once, so
    /// deleting a recorded portion doesn't bring it back.
    pub billed: u8,
}

/// Fields for a new or edited plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallmentInput {
    /// Ignored when editing: a plan stays on its card.
    pub card: u64,
    pub name: String,
    pub category_id: u64,
    pub price: i64,
    pub months: u8,
    pub addon_bps: u32,
    pub bought: NaiveDate,
    /// For a plan already under way: portions billed before it was added
    /// (they're not recorded again). Ignored when editing.
    pub already_billed: u8,
}

/// What an installment transaction is: one portion, or the payoff of every
/// portion from `from` on. Sync uses it to tell duplicates from distinct charges.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallmentPart {
    Portion(u8),
    PayOff { from: u8 },
}

/// A portion expected later in a month, not recorded yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UpcomingPortion {
    pub installment_id: u64,
    pub date: NaiveDate,
    pub amount: i64,
}

impl Installment {
    /// What the whole plan costs, add-on interest included.
    pub fn total(&self) -> i64 {
        self.price + self.price * self.addon_bps as i64 * self.months as i64 / 10_000
    }

    /// Portion `k` (1-based). The last one takes what rounding left over.
    pub fn portion(&self, k: u8) -> i64 {
        let months = self.months.max(1) as i64;
        let each = self.total() / months;
        if k as i64 == months { self.total() - each * (months - 1) } else { each }
    }

    /// Still to be billed.
    pub fn left(&self) -> i64 {
        (self.billed + 1..=self.months).map(|k| self.portion(k)).sum()
    }

    pub fn done(&self) -> bool {
        self.billed >= self.months
    }
}

impl AppData {
    pub fn installment(&self, id: u64) -> Option<&Installment> {
        self.installments.iter().find(|p| p.id == id)
    }

    /// The due date of the bill carrying portion `k`; `None` if the card is gone.
    pub fn portion_due(&self, plan: &Installment, k: u8) -> Option<NaiveDate> {
        let card = self.card(plan.card)?;
        Some(plan.first_due.add_months(k as i32 - 1).day(card.due_day as u32))
    }

    /// The billing date portion `k` is recorded on; `None` if the card is gone.
    pub fn portion_date(&self, plan: &Installment, k: u8) -> Option<NaiveDate> {
        let card = self.card(plan.card)?;
        Some(statement_close(card, self.portion_due(plan, k)?))
    }

    /// Checks a plan's fields; returns the trimmed name. `billed` is how many
    /// portions are already on bills.
    fn check_installment(&self, input: &InstallmentInput, card: u64, billed: u8) -> Result<String, DataError> {
        let name = input.name.trim();
        if name.is_empty() {
            return Err(DataError::EmptyName);
        }
        if input.price <= 0 {
            return Err(DataError::InvalidAmount);
        }
        if !(1..=MAX_MONTHS).contains(&input.months) {
            return Err(DataError::InvalidMonths);
        }
        if self.card(card).is_none() {
            return Err(DataError::MissingCard);
        }
        if billed >= input.months {
            return Err(DataError::FewerMonthsThanBilled);
        }
        Ok(name.to_string())
    }

    pub fn add_installment(&mut self, input: InstallmentInput, today: NaiveDate) -> Result<u64, DataError> {
        let name = self.check_installment(&input, input.card, input.already_billed)?;
        let card = self.card(input.card).expect("checked above");
        let billed = input.already_billed;
        let first_due = if billed == 0 {
            YearMonth::of(first_bill_due(card, input.bought))
        } else {
            // The next bill still collecting purchases carries portion `billed + 1`.
            YearMonth::of(first_bill_due(card, today)).add_months(-(billed as i32))
        };
        let id = self.take_id();
        let mut plan = Installment {
            id,
            card: input.card,
            name,
            category_id: self.valid_category(input.category_id),
            price: input.price,
            months: input.months,
            addon_bps: input.addon_bps,
            bought: input.bought,
            first_due,
            billed,
        };
        if billed > 0 {
            plan.bought = self.portion_date(&plan, 1).expect("card exists");
        }
        self.installments.push(plan);
        Ok(id)
    }

    /// Changes apply to portions not billed yet; recorded ones stay as they
    /// are. The purchase date only moves the schedule while nothing is billed.
    pub fn update_installment(&mut self, id: u64, input: InstallmentInput, _today: NaiveDate) -> Result<(), DataError> {
        let plan = self.installment(id).ok_or(DataError::NotFound)?.clone();
        let name = self.check_installment(&input, plan.card, 0)?;
        if input.months < plan.billed {
            return Err(DataError::FewerMonthsThanBilled);
        }
        let category_id = self.valid_category(input.category_id);
        let first_due = if plan.billed == 0 {
            let card = self.card(plan.card).expect("checked above");
            Some(YearMonth::of(first_bill_due(card, input.bought)))
        } else {
            None
        };
        let p = self.installments.iter_mut().find(|p| p.id == id).expect("found above");
        p.name = name;
        p.category_id = category_id;
        // A finished plan's figures are settled: changing them would reopen it.
        if !plan.done() {
            p.price = input.price;
            p.months = input.months;
            p.addon_bps = input.addon_bps;
        }
        if let Some(first_due) = first_due {
            p.bought = input.bought;
            p.first_due = first_due;
        }
        Ok(())
    }

    /// Bills everything still left as one charge today, and ends the plan.
    pub fn pay_off_installment(&mut self, id: u64, today: NaiveDate) -> Result<(), DataError> {
        let plan = self.installment(id).ok_or(DataError::NotFound)?.clone();
        if plan.done() {
            return Ok(());
        }
        let part = InstallmentPart::PayOff { from: plan.billed + 1 };
        self.record_charge(&plan, part, plan.left(), today, format!("{} paid off", plan.name));
        self.installments.iter_mut().find(|p| p.id == id).expect("found above").billed = plan.months;
        Ok(())
    }

    /// Removes a plan. Portions already recorded stay in your spending.
    pub fn delete_installment(&mut self, id: u64) -> Result<(), DataError> {
        let idx = self.installments.iter().position(|p| p.id == id).ok_or(DataError::NotFound)?;
        self.installments.remove(idx);
        for t in self.transactions.iter_mut().filter(|t| t.installment == Some(id)) {
            t.installment = None;
        }
        Ok(())
    }

    /// The next portion of a plan, if its billing date has come by `today`.
    fn due_portion(&self, plan: &Installment, today: NaiveDate) -> Option<(u8, NaiveDate)> {
        if plan.done() {
            return None;
        }
        let k = plan.billed + 1;
        self.portion_date(plan, k).filter(|d| *d <= today).map(|d| (k, d))
    }

    /// Whether any portion's billing date has come without it being recorded.
    pub fn has_due_portions(&self, today: NaiveDate) -> bool {
        self.installments.iter().any(|p| self.due_portion(p, today).is_some())
    }

    /// Records every portion whose billing date has come as an expense on the
    /// card. Returns the plan names, one per recorded portion.
    pub fn sync_installments(&mut self, today: NaiveDate) -> Vec<String> {
        let mut recorded = Vec::new();
        for i in 0..self.installments.len() {
            while let Some((k, date)) = self.due_portion(&self.installments[i], today) {
                let plan = self.installments[i].clone();
                let note = format!("{} · {k} of {}", plan.name, plan.months);
                self.record_charge(&plan, InstallmentPart::Portion(k), plan.portion(k), date, note);
                self.installments[i].billed = k;
                recorded.push(plan.name);
            }
        }
        recorded
    }

    /// Portions dated in `month` that aren't recorded yet (none for months
    /// before today's).
    pub fn upcoming_portions(&self, month: YearMonth, today: NaiveDate) -> Vec<UpcomingPortion> {
        if month < YearMonth::of(today) {
            return Vec::new();
        }
        let mut out: Vec<UpcomingPortion> = self
            .installments
            .iter()
            .flat_map(|p| {
                (p.billed + 1..=p.months).filter_map(move |k| {
                    let date = self.portion_date(p, k)?;
                    month.contains(date).then(|| UpcomingPortion { installment_id: p.id, date, amount: p.portion(k) })
                })
            })
            .collect();
        out.sort_by_key(|c| c.date);
        out
    }

    fn record_charge(&mut self, plan: &Installment, part: InstallmentPart, amount: i64, date: NaiveDate, note: String) {
        let category_id = self.valid_category(plan.category_id);
        let id = self.take_id();
        self.transactions.push(Transaction {
            id,
            kind: TxKind::Expense,
            amount,
            category_id,
            date,
            note,
            account: Some(plan.card),
            goal: None,
            subscription: None,
            debit: None,
            recipient: None,
            fee_of: None,
            installment: Some(plan.id),
            installment_part: Some(part),
            bank_ref: None,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::CardInput;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    const SHOPPING: u64 = 6;

    /// Billing date the 15th, due the 5th of the next month, ₱100,000 limit.
    fn setup() -> (AppData, u64) {
        card_with(5, Some(15))
    }

    fn card_with(due_day: u8, statement_day: Option<u8>) -> (AppData, u64) {
        let mut data = AppData::default();
        let card = data
            .add_card(CardInput {
                name: "BPI".into(),
                limit: 10_000_000,
                due_day,
                statement_day,
                apr_bps: 0,
                opening_balance: 0,
                opening_date: d(2026, 9, 1),
                opening_billed: None,
            })
            .unwrap();
        (data, card)
    }

    /// ₱36,000 over 12 months at 0%.
    fn phone(card: u64, bought: NaiveDate) -> InstallmentInput {
        InstallmentInput {
            card,
            name: "Phone".into(),
            category_id: SHOPPING,
            price: 3_600_000,
            months: 12,
            addon_bps: 0,
            bought,
            already_billed: 0,
        }
    }

    fn add(data: &mut AppData, input: InstallmentInput, today: NaiveDate) -> Installment {
        let id = data.add_installment(input, today).unwrap();
        data.installment(id).unwrap().clone()
    }

    #[test]
    fn new_plan_starts_on_bill_that_includes_purchase() {
        let (mut data, card) = setup();
        let p = add(&mut data, phone(card, d(2026, 12, 10)), d(2026, 12, 10));
        assert_eq!(p.first_due, YearMonth::new(2027, 1));
        assert_eq!(p.billed, 0);
        assert_eq!(data.portion_date(&p, 1), Some(d(2026, 12, 15)));
        assert_eq!(data.portion_due(&p, 1), Some(d(2027, 1, 5)));
        assert_eq!(data.portion_date(&p, 12), Some(d(2027, 11, 15)));
        // Bought after the billing date: the first portion is on the next bill.
        let later = add(&mut data, phone(card, d(2026, 12, 20)), d(2026, 12, 20));
        assert_eq!(later.first_due, YearMonth::new(2027, 2));
        assert_eq!(data.portion_date(&later, 1), Some(d(2027, 1, 15)));
        // Bought on the billing date itself: that bill.
        let same_day = add(&mut data, phone(card, d(2026, 12, 15)), d(2026, 12, 15));
        assert_eq!(same_day.first_due, YearMonth::new(2027, 1));
    }

    #[test]
    fn zero_percent_portions_split_evenly() {
        let (mut data, card) = setup();
        let p = add(&mut data, phone(card, d(2026, 12, 10)), d(2026, 12, 10));
        assert_eq!(p.total(), 3_600_000);
        assert_eq!(p.portion(1), 300_000);
        assert_eq!(p.portion(12), 300_000);
        assert_eq!(p.left(), 3_600_000);
        assert!(!p.done());
    }

    #[test]
    fn addon_rate_adds_interest_and_last_portion_takes_remainder() {
        let (mut data, card) = setup();
        let input = InstallmentInput { price: 1_000_000, months: 6, addon_bps: 79, ..phone(card, d(2026, 12, 10)) };
        let p = add(&mut data, input, d(2026, 12, 10));
        assert_eq!(p.total(), 1_047_400);
        assert_eq!(p.portion(1), 174_566);
        assert_eq!(p.portion(5), 174_566);
        assert_eq!(p.portion(6), 174_570);
        assert_eq!((1..=6).map(|k| p.portion(k)).sum::<i64>(), 1_047_400);
    }

    #[test]
    fn existing_plan_continues_on_next_open_bill() {
        let (mut data, card) = setup();
        // The Dec 15 bill is out; the next one closes Jan 15 (due Feb 5): portion 5.
        let input = InstallmentInput { already_billed: 4, ..phone(card, d(2026, 12, 21)) };
        let p = add(&mut data, input, d(2026, 12, 21));
        assert_eq!(p.first_due, YearMonth::new(2026, 10));
        assert_eq!(p.billed, 4);
        assert_eq!(p.bought, d(2026, 9, 15));
        assert_eq!(data.portion_date(&p, 5), Some(d(2027, 1, 15)));
        assert_eq!(p.left(), 2_400_000);
    }

    #[test]
    fn portion_dates_clamp_in_february() {
        // Billing date the 31st, due the 20th.
        let (mut data, card) = card_with(20, Some(31));
        let p = add(&mut data, phone(card, d(2027, 1, 31)), d(2027, 1, 31));
        assert_eq!(p.first_due, YearMonth::new(2027, 2));
        assert_eq!(data.portion_date(&p, 1), Some(d(2027, 1, 31)));
        assert_eq!(data.portion_date(&p, 2), Some(d(2027, 2, 28)));
        assert_eq!(data.portion_date(&p, 3), Some(d(2027, 3, 31)));
    }

    fn plan_txs(data: &AppData, id: u64) -> Vec<&crate::model::Transaction> {
        data.transactions.iter().filter(|t| t.installment == Some(id)).collect()
    }

    #[test]
    fn portions_recorded_once() {
        let (mut data, card) = setup();
        let id = data.add_installment(phone(card, d(2026, 10, 1)), d(2026, 10, 1)).unwrap();
        assert!(data.has_due_portions(d(2026, 12, 21)));
        assert_eq!(data.sync_installments(d(2026, 12, 21)), vec!["Phone", "Phone", "Phone"]);
        assert!(!data.has_due_portions(d(2026, 12, 21)));
        assert!(data.sync_installments(d(2026, 12, 21)).is_empty());
        let txs = plan_txs(&data, id);
        let dates: Vec<_> = txs.iter().map(|t| t.date).collect();
        assert_eq!(dates, vec![d(2026, 10, 15), d(2026, 11, 15), d(2026, 12, 15)]);
        let t = txs[2];
        assert_eq!((t.kind, t.amount, t.account, t.category_id, t.debit), (TxKind::Expense, 300_000, Some(card), SHOPPING, None));
        assert_eq!(t.note, "Phone · 3 of 12");
        assert_eq!(data.installment(id).unwrap().billed, 3);
    }

    #[test]
    fn existing_plan_records_only_new_portions() {
        let (mut data, card) = setup();
        let input = InstallmentInput { already_billed: 4, ..phone(card, d(2026, 12, 21)) };
        let id = data.add_installment(input, d(2026, 12, 21)).unwrap();
        assert!(data.sync_installments(d(2026, 12, 21)).is_empty());
        assert_eq!(data.sync_installments(d(2027, 1, 15)).len(), 1);
        assert_eq!(plan_txs(&data, id)[0].note, "Phone · 5 of 12");
    }

    #[test]
    fn deleted_portion_not_recreated() {
        let (mut data, card) = setup();
        let id = data.add_installment(phone(card, d(2026, 12, 1)), d(2026, 12, 1)).unwrap();
        data.sync_installments(d(2026, 12, 20));
        let tx = plan_txs(&data, id)[0].id;
        data.delete_transaction(tx);
        assert!(data.sync_installments(d(2026, 12, 21)).is_empty());
        assert_eq!(data.installment(id).unwrap().billed, 1);
    }

    #[test]
    fn plan_stops_after_last_portion() {
        let (mut data, card) = setup();
        let id = data.add_installment(InstallmentInput { months: 3, ..phone(card, d(2026, 1, 1)) }, d(2026, 1, 1)).unwrap();
        assert_eq!(data.sync_installments(d(2026, 12, 21)).len(), 3);
        let p = data.installment(id).unwrap();
        assert!(p.done());
        assert_eq!(p.left(), 0);
        assert_eq!(plan_txs(&data, id).iter().map(|t| t.amount).sum::<i64>(), 3_600_000);
    }

    #[test]
    fn edit_changes_only_future_portions() {
        let (mut data, card) = setup();
        let id = data.add_installment(phone(card, d(2026, 10, 1)), d(2026, 10, 1)).unwrap();
        data.sync_installments(d(2026, 12, 21));
        let input = InstallmentInput { price: 4_800_000, name: "New phone".into(), ..phone(card, d(2026, 10, 1)) };
        data.update_installment(id, input, d(2026, 12, 21)).unwrap();
        assert!(plan_txs(&data, id).iter().all(|t| t.amount == 300_000));
        let p = data.installment(id).unwrap();
        assert_eq!((p.name.as_str(), p.portion(4), p.left(), p.billed), ("New phone", 400_000, 3_600_000, 3));
        assert_eq!(p.first_due, YearMonth::new(2026, 11));
    }

    #[test]
    fn edit_moves_schedule_only_before_billing() {
        let (mut data, card) = setup();
        let id = data.add_installment(phone(card, d(2026, 12, 10)), d(2026, 12, 10)).unwrap();
        data.update_installment(id, phone(card, d(2026, 12, 20)), d(2026, 12, 10)).unwrap();
        assert_eq!(data.installment(id).unwrap().first_due, YearMonth::new(2027, 2));
        // A plan stays on its card.
        data.update_installment(id, InstallmentInput { card: 999, ..phone(card, d(2026, 12, 20)) }, d(2026, 12, 10)).unwrap();
        assert_eq!(data.installment(id).unwrap().card, card);
    }

    #[test]
    fn edit_cannot_go_below_billed() {
        let (mut data, card) = setup();
        let id = data.add_installment(phone(card, d(2026, 10, 1)), d(2026, 10, 1)).unwrap();
        data.sync_installments(d(2026, 12, 21));
        let input = InstallmentInput { months: 2, ..phone(card, d(2026, 10, 1)) };
        assert_eq!(data.update_installment(id, input, d(2026, 12, 21)), Err(DataError::FewerMonthsThanBilled));
        // Exactly the months billed so far ends the plan.
        let input = InstallmentInput { months: 3, ..phone(card, d(2026, 10, 1)) };
        data.update_installment(id, input, d(2026, 12, 21)).unwrap();
        assert!(data.installment(id).unwrap().done());
        assert_eq!(data.update_installment(999, phone(card, d(2026, 10, 1)), d(2026, 12, 21)), Err(DataError::NotFound));
    }

    #[test]
    fn pay_off_bills_the_rest_today() {
        let (mut data, card) = setup();
        let id = data.add_installment(phone(card, d(2026, 10, 1)), d(2026, 10, 1)).unwrap();
        data.sync_installments(d(2026, 12, 21));
        data.pay_off_installment(id, d(2026, 12, 21)).unwrap();
        let txs = plan_txs(&data, id);
        let last = txs.last().unwrap();
        assert_eq!((last.amount, last.date, last.account), (2_700_000, d(2026, 12, 21), Some(card)));
        assert_eq!(last.note, "Phone paid off");
        assert!(data.installment(id).unwrap().done());
        assert!(data.sync_installments(d(2027, 6, 1)).is_empty());
        // Paying off a finished plan does nothing.
        data.pay_off_installment(id, d(2027, 6, 1)).unwrap();
        assert_eq!(plan_txs(&data, id).len(), 4);
    }

    #[test]
    fn editing_a_finished_plan_keeps_it_finished() {
        let (mut data, card) = setup();
        let id = data.add_installment(phone(card, d(2026, 10, 1)), d(2026, 10, 1)).unwrap();
        data.sync_installments(d(2026, 12, 21));
        data.pay_off_installment(id, d(2026, 12, 21)).unwrap();
        let input = InstallmentInput { months: 18, price: 9_000_000, name: "Old phone".into(), ..phone(card, d(2026, 10, 1)) };
        data.update_installment(id, input, d(2026, 12, 21)).unwrap();
        let p = data.installment(id).unwrap();
        assert_eq!((p.name.as_str(), p.months, p.price), ("Old phone", 12, 3_600_000));
        assert!(p.done());
        assert!(data.sync_installments(d(2027, 12, 1)).is_empty());
    }

    #[test]
    fn delete_keeps_recorded_portions() {
        let (mut data, card) = setup();
        let id = data.add_installment(phone(card, d(2026, 10, 1)), d(2026, 10, 1)).unwrap();
        data.sync_installments(d(2026, 12, 21));
        data.delete_installment(id).unwrap();
        assert!(data.installments.is_empty());
        assert_eq!(data.transactions.len(), 3);
        assert!(data.transactions.iter().all(|t| t.installment.is_none()));
        assert_eq!(data.delete_installment(id), Err(DataError::NotFound));
    }

    #[test]
    fn deleting_card_removes_its_plans() {
        let (mut data, card) = setup();
        data.add_installment(phone(card, d(2026, 10, 1)), d(2026, 10, 1)).unwrap();
        data.delete_card(card).unwrap();
        assert!(data.installments.is_empty());
    }

    #[test]
    fn normalize_drops_orphans() {
        let (mut data, card) = setup();
        let id = data.add_installment(phone(card, d(2026, 10, 1)), d(2026, 10, 1)).unwrap();
        data.sync_installments(d(2026, 12, 21));
        let mut copy = data.clone();
        copy.installments[0].billed = 40;
        copy.installments[0].category_id = 555;
        let copy = copy.normalize();
        assert_eq!(copy.installments[0].billed, 12);
        assert_eq!(copy.installments[0].category_id, crate::model::OTHER_CATEGORY_ID);
        // The plan's card is gone: the plan goes, and its portions lose the link.
        data.cards.clear();
        let data = data.normalize();
        assert!(data.installments.is_empty());
        assert!(data.transactions.iter().all(|t| t.installment.is_none()));
        // Ids of plans count toward next_id.
        let mut fresh = AppData::default();
        fresh.installments.push(Installment { id: 500, ..copy.installments[0].clone() });
        assert!(fresh.normalize().next_id > 500);
        let _ = id;
    }

    #[test]
    fn installment_ties_up_available_credit() {
        let (mut data, card) = setup();
        data.add_installment(phone(card, d(2026, 12, 10)), d(2026, 12, 10)).unwrap();
        data.sync_installments(d(2026, 12, 21));
        let s = crate::accounts::card_status(&data, data.card(card).unwrap(), d(2026, 12, 21), YearMonth::new(2026, 12));
        assert_eq!(s.balance, 300_000);
        assert_eq!(s.on_installment, 3_300_000);
        assert_eq!(s.available, 6_400_000);
        assert!((s.utilization - 0.36).abs() < 1e-9);
        // Only the billed portion is due.
        assert_eq!(s.amount_due, 300_000);
    }

    #[test]
    fn installment_portion_is_a_fixed_payment() {
        let (mut data, card) = setup();
        data.settings.salary = 3_100_000;
        data.add_installment(phone(card, d(2026, 12, 10)), d(2026, 12, 10)).unwrap();
        data.sync_installments(d(2026, 12, 21));
        let s = crate::MonthSummary::compute(&data, YearMonth::new(2026, 12), d(2026, 12, 21));
        assert_eq!(s.spent, 300_000);
        assert_eq!(s.large_daily[14], 300_000);
    }

    #[test]
    fn coming_portion_is_set_aside() {
        let (mut data, card) = setup();
        data.add_installment(phone(card, d(2026, 12, 10)), d(2026, 12, 10)).unwrap();
        // Not billed yet on Dec 10: Dec 15's portion is set aside.
        let s = crate::MonthSummary::compute(&data, YearMonth::new(2026, 12), d(2026, 12, 10));
        assert_eq!(s.upcoming_daily[14], 300_000);
        assert_eq!(s.spent, 0);
        // Bought after the billing date: January's plan sets it aside.
        let (mut data, card) = setup();
        data.add_installment(phone(card, d(2026, 12, 20)), d(2026, 12, 20)).unwrap();
        let jan = crate::MonthSummary::compute(&data, YearMonth::new(2027, 1), d(2026, 12, 21));
        assert_eq!(jan.upcoming_daily[14], 300_000);
        // Past months set nothing aside.
        let nov = crate::MonthSummary::compute(&data, YearMonth::new(2026, 11), d(2026, 12, 21));
        assert_eq!(nov.upcoming_total(), 0);
        assert_eq!(
            data.upcoming_portions(YearMonth::new(2027, 1), d(2026, 12, 21)),
            vec![UpcomingPortion { installment_id: data.installments[0].id, date: d(2027, 1, 15), amount: 300_000 }]
        );
    }

    #[test]
    fn rejects_bad_input() {
        let (mut data, card) = setup();
        let today = d(2026, 12, 10);
        let base = phone(card, today);
        let err = |data: &mut AppData, input| data.add_installment(input, today).unwrap_err();
        assert_eq!(err(&mut data, InstallmentInput { name: "  ".into(), ..base.clone() }), DataError::EmptyName);
        assert_eq!(err(&mut data, InstallmentInput { price: 0, ..base.clone() }), DataError::InvalidAmount);
        assert_eq!(err(&mut data, InstallmentInput { months: 0, ..base.clone() }), DataError::InvalidMonths);
        assert_eq!(err(&mut data, InstallmentInput { months: 61, ..base.clone() }), DataError::InvalidMonths);
        assert_eq!(err(&mut data, InstallmentInput { card: 999, ..base.clone() }), DataError::MissingCard);
        assert_eq!(
            err(&mut data, InstallmentInput { already_billed: 12, ..base.clone() }),
            DataError::FewerMonthsThanBilled
        );
        assert!(data.installments.is_empty());
        // A trimmed name, and an unknown category falls back to Other.
        let p = add(&mut data, InstallmentInput { name: " Phone ".into(), category_id: 999, ..base }, today);
        assert_eq!(p.name, "Phone");
        assert_eq!(p.category_id, crate::model::OTHER_CATEGORY_ID);
    }
}
