//! Monthly subscriptions: fixed charges that Runway records as expenses on
//! their billing day, and sets aside in the plan before they arrive.

use chrono::{NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize};

use crate::model::{AppData, DataError, Transaction, TxKind};
use crate::month::YearMonth;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subscription {
    pub id: u64,
    pub name: String,
    /// Charged every month, in cents.
    pub amount: i64,
    /// Day of the month it's charged (clamped to short months).
    pub billing_day: u8,
    pub category_id: u64,
    /// Card it's charged to; `None` = cash or debit.
    #[serde(default)]
    pub account: Option<u64>,
    /// Debit card it's charged to, when not on a credit card.
    #[serde(default)]
    pub debit: Option<u64>,
    /// Charges on or after this date are recorded.
    pub start: NaiveDate,
    #[serde(default)]
    pub paused: bool,
    /// Month of the latest recorded charge. Each month is charged once, so
    /// deleting a recorded charge doesn't bring it back.
    #[serde(default)]
    pub last_charged: Option<YearMonth>,
}

impl Subscription {
    pub fn charge_date(&self, month: YearMonth) -> NaiveDate {
        month.day(self.billing_day as u32)
    }

    fn charged(&self, month: YearMonth) -> bool {
        self.last_charged.is_some_and(|l| l >= month)
    }

    /// The next charge Runway will record, if the subscription is active.
    pub fn next_charge(&self, today: NaiveDate) -> Option<NaiveDate> {
        if self.paused {
            return None;
        }
        let mut month = YearMonth::of(today.max(self.start));
        for _ in 0..3 {
            let d = self.charge_date(month);
            if !self.charged(month) && d >= self.start {
                return Some(d);
            }
            month = month.next();
        }
        None
    }
}

/// Fields for a new or edited subscription.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubscriptionInput {
    pub name: String,
    pub amount: i64,
    pub billing_day: u8,
    pub category_id: u64,
    pub account: Option<u64>,
    pub debit: Option<u64>,
    pub start: NaiveDate,
}

/// How many days before a charge its phone reminder arrives, and at what hour.
pub const REMINDER_DAYS: i64 = 3;
pub const REMINDER_HOUR: u32 = 9;

/// A phone notification for an upcoming subscription charge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Reminder {
    /// Stable for the same subscription and month, so rescheduling replaces it.
    pub id: i32,
    /// Local time it should arrive.
    pub at: NaiveDateTime,
    pub title: String,
    pub body: String,
}

/// A charge expected later in a month.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UpcomingCharge {
    pub subscription_id: u64,
    pub date: NaiveDate,
    pub amount: i64,
}

impl AppData {
    pub fn subscription(&self, id: u64) -> Option<&Subscription> {
        self.subscriptions.iter().find(|s| s.id == id)
    }

    fn check_subscription(&self, input: &SubscriptionInput, except: u64) -> Result<String, DataError> {
        let name = input.name.trim();
        if name.is_empty() {
            return Err(DataError::EmptyName);
        }
        if self.subscriptions.iter().any(|s| s.id != except && s.name.eq_ignore_ascii_case(name)) {
            return Err(DataError::DuplicateName);
        }
        if input.amount <= 0 {
            return Err(DataError::InvalidAmount);
        }
        if !(1..=31).contains(&input.billing_day) {
            return Err(DataError::InvalidDay);
        }
        if input.account.is_some_and(|a| self.card(a).is_none()) {
            return Err(DataError::MissingCard);
        }
        if input.account.is_none() && input.debit.is_some_and(|a| self.debit_account(a).is_none()) {
            return Err(DataError::MissingDebit);
        }
        Ok(name.to_string())
    }

    pub fn add_subscription(&mut self, input: SubscriptionInput) -> Result<u64, DataError> {
        let name = self.check_subscription(&input, 0)?;
        let category_id = self.valid_category(input.category_id);
        let id = self.take_id();
        self.subscriptions.push(Subscription {
            id,
            name,
            amount: input.amount,
            billing_day: input.billing_day,
            category_id,
            account: input.account,
            debit: input.debit.filter(|_| input.account.is_none()),
            start: input.start,
            paused: false,
            last_charged: None,
        });
        Ok(id)
    }

    /// Changes apply to future charges; ones already recorded stay as they are.
    pub fn update_subscription(&mut self, id: u64, input: SubscriptionInput) -> Result<(), DataError> {
        let name = self.check_subscription(&input, id)?;
        let category_id = self.valid_category(input.category_id);
        let sub = self.subscriptions.iter_mut().find(|s| s.id == id).ok_or(DataError::NotFound)?;
        sub.name = name;
        sub.amount = input.amount;
        sub.billing_day = input.billing_day;
        sub.category_id = category_id;
        sub.account = input.account;
        sub.debit = input.debit.filter(|_| input.account.is_none());
        sub.start = input.start;
        Ok(())
    }

    /// Pausing stops new charges. Resuming starts again from today, without
    /// back-filling the months it was paused.
    pub fn set_subscription_paused(&mut self, id: u64, paused: bool, today: NaiveDate) -> Result<(), DataError> {
        let sub = self.subscriptions.iter_mut().find(|s| s.id == id).ok_or(DataError::NotFound)?;
        if sub.paused && !paused {
            sub.start = today;
        }
        sub.paused = paused;
        Ok(())
    }

    /// Removes a subscription. Charges already recorded stay in your spending.
    pub fn delete_subscription(&mut self, id: u64) -> Result<(), DataError> {
        let idx = self.subscriptions.iter().position(|s| s.id == id).ok_or(DataError::NotFound)?;
        self.subscriptions.remove(idx);
        for t in self.transactions.iter_mut().filter(|t| t.subscription == Some(id)) {
            t.subscription = None;
        }
        Ok(())
    }

    /// Charges whose billing day has come but that aren't recorded yet.
    pub fn due_subscription_charges(&self, today: NaiveDate) -> Vec<(u64, NaiveDate)> {
        let mut out = Vec::new();
        for sub in self.subscriptions.iter().filter(|s| !s.paused && s.start <= today) {
            let mut month = YearMonth::of(sub.start);
            if let Some(last) = sub.last_charged {
                month = month.max(last.next());
            }
            while month <= YearMonth::of(today) {
                let d = sub.charge_date(month);
                if d >= sub.start && d <= today {
                    out.push((sub.id, d));
                }
                month = month.next();
            }
        }
        out.sort_by_key(|(_, d)| *d);
        out
    }

    /// Records every charge that has come due as an expense. Returns the names
    /// of the subscriptions charged, one per recorded charge.
    pub fn sync_subscriptions(&mut self, today: NaiveDate) -> Vec<String> {
        let mut charged = Vec::new();
        for (id, date) in self.due_subscription_charges(today) {
            let Some(sub) = self.subscription(id).cloned() else { continue };
            let account = sub.account.filter(|a| self.card(*a).is_some());
            let debit = sub.debit.filter(|a| account.is_none() && self.debit_account(*a).is_some());
            let category_id = self.valid_category(sub.category_id);
            let tx_id = self.take_id();
            self.transactions.push(Transaction {
                id: tx_id,
                kind: TxKind::Expense,
                amount: sub.amount,
                category_id,
                date,
                note: sub.name.clone(),
                account,
                goal: None,
                subscription: Some(id),
                debit,
                recipient: None,
                fee_of: None,
                installment: None,
                installment_part: None,
                bank_ref: None,
            });
            if let Some(s) = self.subscriptions.iter_mut().find(|s| s.id == id) {
                s.last_charged = Some(YearMonth::of(date));
            }
            charged.push(sub.name);
        }
        charged
    }

    /// Subscription charges still to come in `month` (none for past months).
    /// Reminders for charges in the next `horizon_days`, `REMINDER_DAYS`
    /// before each at `REMINDER_HOUR`. Only ones still ahead of `now`, so
    /// opening the app again never repeats a reminder.
    pub fn subscription_reminders(&self, now: NaiveDateTime, horizon_days: i64) -> Vec<Reminder> {
        let last_day = now.date() + chrono::Duration::days(horizon_days);
        let mut out = Vec::new();
        for s in self.subscriptions.iter().filter(|s| !s.paused) {
            let paid_with = s
                .account
                .and_then(|id| self.card(id).map(|c| c.name.clone()))
                .or_else(|| s.debit.and_then(|id| self.debit_account(id).map(|a| a.name.clone())));
            let mut month = YearMonth::of(now.date());
            while month.day(1) <= last_day {
                let date = s.charge_date(month);
                let at = (date - chrono::Duration::days(REMINDER_DAYS)).and_hms_opt(REMINDER_HOUR, 0, 0);
                if let Some(at) = at
                    && !s.charged(month)
                    && date >= s.start
                    && date <= last_day
                    && at > now
                {
                    let from = paid_with.as_ref().map(|n| format!(" from {n}")).unwrap_or_default();
                    out.push(Reminder {
                        id: ((s.id % 100_000) * 100 + ((month.year as u64 * 12 + month.month as u64) % 100)) as i32,
                        at,
                        title: format!("{} renews in {REMINDER_DAYS} days", s.name),
                        body: format!(
                            "{} on {}{from}. Cancel before then if you don't need it.",
                            crate::PESO.format(s.amount),
                            date.format("%b %-d")
                        ),
                    });
                }
                month = month.next();
            }
        }
        out.sort_by_key(|r| r.at);
        out
    }

    pub fn upcoming_charges(&self, month: YearMonth, today: NaiveDate) -> Vec<UpcomingCharge> {
        if month < YearMonth::of(today) {
            return Vec::new();
        }
        let mut out: Vec<UpcomingCharge> = self
            .subscriptions
            .iter()
            .filter(|s| !s.paused && !s.charged(month))
            .map(|s| UpcomingCharge { subscription_id: s.id, date: s.charge_date(month), amount: s.amount })
            .filter(|c| {
                let sub = self.subscription(c.subscription_id).expect("listed above");
                c.date >= sub.start
            })
            .collect();
        out.sort_by_key(|c| c.date);
        out
    }

    /// What active subscriptions cost per month.
    pub fn subscriptions_monthly_total(&self) -> i64 {
        self.subscriptions.iter().filter(|s| !s.paused).map(|s| s.amount).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{CardInput, TxInput};

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn netflix(start: NaiveDate) -> SubscriptionInput {
        SubscriptionInput {
            name: "Netflix".into(),
            amount: 54_900,
            billing_day: 15,
            category_id: 7,
            account: None,
            start,
            debit: None,
        }
    }

    #[test]
    fn charges_each_month_once() {
        let mut data = AppData::default();
        let id = data.add_subscription(netflix(d(2026, 10, 1))).unwrap();
        assert_eq!(data.sync_subscriptions(d(2026, 12, 14)), vec!["Netflix", "Netflix"]);
        // Running again changes nothing.
        assert!(data.sync_subscriptions(d(2026, 12, 14)).is_empty());
        let dates: Vec<_> = data.transactions.iter().map(|t| t.date).collect();
        assert_eq!(dates, vec![d(2026, 10, 15), d(2026, 11, 15)]);
        assert!(data.transactions.iter().all(|t| t.subscription == Some(id) && t.note == "Netflix"));
        assert_eq!(data.subscription(id).unwrap().next_charge(d(2026, 12, 14)), Some(d(2026, 12, 15)));
        // The billing day arrives.
        assert_eq!(data.sync_subscriptions(d(2026, 12, 15)).len(), 1);
        assert_eq!(data.subscription(id).unwrap().next_charge(d(2026, 12, 15)), Some(d(2027, 1, 15)));
    }

    #[test]
    fn deleted_charge_is_not_recreated() {
        let mut data = AppData::default();
        data.add_subscription(netflix(d(2026, 12, 1))).unwrap();
        data.sync_subscriptions(d(2026, 12, 20));
        let tx = data.transactions[0].id;
        data.delete_transaction(tx);
        assert!(data.sync_subscriptions(d(2026, 12, 21)).is_empty());
        assert!(data.transactions.is_empty());
    }

    #[test]
    fn start_after_billing_day_waits_for_next_month() {
        let mut data = AppData::default();
        data.add_subscription(netflix(d(2026, 12, 16))).unwrap();
        assert!(data.sync_subscriptions(d(2026, 12, 20)).is_empty());
        let up = data.upcoming_charges(YearMonth::new(2026, 12), d(2026, 12, 20));
        assert!(up.is_empty());
        let next = data.upcoming_charges(YearMonth::new(2027, 1), d(2026, 12, 20));
        assert_eq!(next[0].date, d(2027, 1, 15));
    }

    #[test]
    fn pause_skips_months_and_resume_starts_today() {
        let mut data = AppData::default();
        let id = data.add_subscription(netflix(d(2026, 9, 1))).unwrap();
        data.sync_subscriptions(d(2026, 9, 20));
        data.set_subscription_paused(id, true, d(2026, 9, 20)).unwrap();
        assert!(data.sync_subscriptions(d(2026, 11, 20)).is_empty());
        assert_eq!(data.subscriptions_monthly_total(), 0);
        data.set_subscription_paused(id, false, d(2026, 11, 20)).unwrap();
        assert!(data.sync_subscriptions(d(2026, 11, 30)).is_empty());
        assert_eq!(data.sync_subscriptions(d(2026, 12, 15)).len(), 1);
    }

    #[test]
    fn card_subscriptions_count_on_the_card() {
        let mut data = AppData::default();
        let card = data
            .add_card(CardInput {
                name: "Visa".into(),
                limit: 5_000_000,
                due_day: 22,
                statement_day: Some(1),
                apr_bps: 0,
                opening_balance: 0,
                opening_date: d(2026, 12, 1),
                opening_billed: None,
            })
            .unwrap();
        let id = data.add_subscription(SubscriptionInput { account: Some(card), ..netflix(d(2026, 12, 1)) }).unwrap();
        data.sync_subscriptions(d(2026, 12, 15));
        assert_eq!(data.transactions[0].account, Some(card));
        // Removing the card moves the subscription to cash.
        data.delete_card(card).unwrap();
        assert_eq!(data.subscription(id).unwrap().account, None);
        assert_eq!(
            data.add_subscription(SubscriptionInput { name: "Spotify".into(), account: Some(999), ..netflix(d(2026, 12, 1)) }),
            Err(DataError::MissingCard)
        );
    }

    #[test]
    fn upcoming_charges_are_set_aside_in_the_plan() {
        use crate::analysis::MonthSummary;
        let mut data = AppData::default();
        data.settings.salary = 3_100_000; // 31,000 → 24,800 plan at a 20% goal
        let today = d(2026, 12, 1);
        let month = YearMonth::of(today);
        let without = MonthSummary::compute(&data, month, today);
        data.add_subscription(SubscriptionInput { amount: 310_000, ..netflix(today) }).unwrap();
        let with = MonthSummary::compute(&data, month, today);
        assert_eq!(with.upcoming_total(), 310_000);
        assert_eq!(without.daily_allowance() - with.daily_allowance(), 10_000);
        assert_eq!(with.projected_spend(), 310_000);
        // Once charged it's spending, not upcoming, and it doesn't count as day-to-day.
        data.sync_subscriptions(d(2026, 12, 15));
        let later = MonthSummary::compute(&data, month, d(2026, 12, 15));
        assert_eq!((later.upcoming_total(), later.spent, later.average_daily()), (0, 310_000, 0));
    }

    #[test]
    fn editing_a_recorded_charge_keeps_the_link() {
        let mut data = AppData::default();
        let id = data.add_subscription(netflix(d(2026, 12, 1))).unwrap();
        data.sync_subscriptions(d(2026, 12, 15));
        let tx = data.transactions[0].clone();
        data.update_transaction(
            tx.id,
            TxInput {
                kind: TxKind::Expense,
                amount: 60_000,
                category_id: 7,
                date: tx.date,
                note: tx.note.clone(),
                account: None,
                goal: None,
                debit: None,
                recipient: None,
            },
        )
        .unwrap();
        assert_eq!(data.transactions[0].subscription, Some(id));
        data.delete_subscription(id).unwrap();
        assert_eq!(data.transactions[0].subscription, None);
        assert_eq!(data.transactions[0].amount, 60_000);
    }

    fn at(y: i32, m: u32, day: u32, hour: u32) -> chrono::NaiveDateTime {
        d(y, m, day).and_hms_opt(hour, 0, 0).unwrap()
    }

    #[test]
    fn reminders_come_three_days_before_at_nine() {
        let mut data = AppData::default();
        data.add_subscription(netflix(d(2026, 12, 1))).unwrap();
        let r = data.subscription_reminders(at(2026, 12, 1, 8), 60);
        let times: Vec<_> = r.iter().map(|r| r.at).collect();
        assert_eq!(times, vec![at(2026, 12, 12, 9), at(2027, 1, 12, 9)]);
        assert_eq!(r[0].title, "Netflix renews in 3 days");
        assert_eq!(r[0].body, "₱549.00 on Dec 15. Cancel before then if you don't need it.");
        assert_ne!(r[0].id, r[1].id);
    }

    #[test]
    fn reminders_name_the_card_and_skip_past_or_paused_ones() {
        let mut data = AppData::default();
        let card = data
            .add_card(CardInput {
                name: "Mastercard".into(),
                limit: 5_000_000,
                due_day: 20,
                statement_day: None,
                apr_bps: 0,
                opening_balance: 0,
                opening_date: d(2026, 12, 1),
                opening_billed: None,
            })
            .unwrap();
        let mut input = netflix(d(2026, 12, 1));
        input.account = Some(card);
        let id = data.add_subscription(input).unwrap();
        // Dec 12 9:00 has passed: only January's reminder is left.
        let r = data.subscription_reminders(at(2026, 12, 13, 10), 60);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].at, at(2027, 1, 12, 9));
        assert_eq!(r[0].body, "₱549.00 on Jan 15 from Mastercard. Cancel before then if you don't need it.");
        // The same charge keeps its id between runs, so rescheduling replaces it.
        assert_eq!(r[0].id, data.subscription_reminders(at(2026, 12, 20, 10), 60)[0].id);
        data.subscriptions.iter_mut().find(|s| s.id == id).unwrap().paused = true;
        assert!(data.subscription_reminders(at(2026, 12, 13, 10), 60).is_empty());
    }

    #[test]
    fn reminders_stay_within_the_horizon_and_after_the_start() {
        let mut data = AppData::default();
        data.add_subscription(netflix(d(2027, 2, 1))).unwrap();
        let r = data.subscription_reminders(at(2026, 12, 1, 8), 60);
        assert!(r.is_empty(), "{r:?}");
        let r = data.subscription_reminders(at(2027, 1, 20, 8), 30);
        assert_eq!(r.iter().map(|r| r.at).collect::<Vec<_>>(), vec![at(2027, 2, 12, 9)]);
    }

}
