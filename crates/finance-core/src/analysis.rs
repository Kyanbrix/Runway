//! Turns raw transactions into the numbers the screens show for one month.

use chrono::{Datelike, NaiveDate, Weekday};

use crate::model::{AppData, CategoryKind, TxKind};
use crate::month::YearMonth;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CategorySpend {
    pub category_id: u64,
    pub name: String,
    pub kind: CategoryKind,
    pub color_slot: Option<u8>,
    pub spent: i64,
    pub budget: i64,
    pub count: usize,
}

impl CategorySpend {
    /// Spent as a share of budget (0.0 when no budget is set).
    pub fn budget_ratio(&self) -> f64 {
        if self.budget > 0 {
            self.spent as f64 / self.budget as f64
        } else {
            0.0
        }
    }
}

/// Where the month stands relative to the calendar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MonthTiming {
    Past,
    Current { today: u32 },
    Future,
}

/// How spending compares with an even spread of the plan across the month.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pace {
    /// Spent less than an even pace would by now.
    Under,
    /// Within 10% of even pace.
    OnTrack,
    /// Ahead of even pace — money runs out before the month does.
    Over,
    /// Spent more than the whole plan already.
    Overspent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonthSummary {
    pub month: YearMonth,
    pub timing: MonthTiming,
    pub salary: i64,
    pub extra_income: i64,
    pub spent: i64,
    pub savings_goal_pct: u8,
    /// Sorted by amount spent, largest first. Includes budgeted categories with no spending.
    pub by_category: Vec<CategorySpend>,
    /// Spending per day of month; index 0 is the 1st.
    pub daily: Vec<i64>,
    pub needs: i64,
    pub wants: i64,
    pub expense_count: usize,
    /// Of `spent`, how much went on credit cards.
    pub card_spent: i64,
    /// Moved into savings accounts this month.
    pub moved_to_savings: i64,
    /// Taken out of savings accounts this month.
    pub taken_from_savings: i64,
    /// Paid off credit cards this month (not spending).
    pub card_payments: i64,
    /// Loan payments made or due this month, set aside from the plan.
    pub loan_payments: i64,
    /// Fixed payments per day: large one-offs (rent, tuition…), subscription
    /// charges and installment portions. They're counted on the day they're paid instead of being spread
    /// across the month, and left out of day-to-day spending.
    pub large_daily: Vec<i64>,
    /// Subscription charges and installment portions still to come this
    /// month, per day. The plan sets
    /// them aside before they arrive.
    pub upcoming_daily: Vec<i64>,
}

impl MonthSummary {
    pub fn compute(data: &AppData, month: YearMonth, today: NaiveDate) -> Self {
        let timing = if month < YearMonth::of(today) {
            MonthTiming::Past
        } else if month == YearMonth::of(today) {
            MonthTiming::Current { today: today.day() }
        } else {
            MonthTiming::Future
        };

        let mut daily = vec![0i64; month.days() as usize];
        let mut large_daily = vec![0i64; month.days() as usize];
        let mut upcoming_daily = vec![0i64; month.days() as usize];
        for c in data.upcoming_charges(month, today) {
            upcoming_daily[(c.date.day() - 1) as usize] += c.amount;
        }
        for c in data.upcoming_portions(month, today) {
            upcoming_daily[(c.date.day() - 1) as usize] += c.amount;
        }
        let salary = data.salary_for(month);
        let month_income: i64 = salary
            + data
                .transactions
                .iter()
                .filter(|t| t.kind == TxKind::Income && month.contains(t.date))
                .map(|t| t.amount)
                .sum::<i64>();
        let loan_payments = data.loan_reserve(month, today);
        let plan = month_income - month_income * data.settings.savings_goal_pct as i64 / 100 - loan_payments;
        let mut by_category: Vec<CategorySpend> = data
            .categories
            .iter()
            .map(|c| CategorySpend {
                category_id: c.id,
                name: c.name.clone(),
                kind: c.kind,
                color_slot: c.color_slot,
                spent: 0,
                budget: c.budget,
                count: 0,
            })
            .collect();
        let (mut extra_income, mut spent, mut needs, mut wants, mut expense_count) =
            (0, 0, 0, 0, 0);
        let (mut card_spent, mut moved_to_savings, mut taken_from_savings, mut card_payments) = (0, 0, 0, 0);

        for tx in data.transactions.iter().filter(|t| month.contains(t.date)) {
            match tx.kind {
                TxKind::Income => extra_income += tx.amount,
                TxKind::CardPayment => card_payments += tx.amount,
                // Held by the bank, not saved.
                TxKind::SavingsDeposit | TxKind::SavingsWithdrawal if data.is_security_deposit(tx.account) => {}
                TxKind::SavingsDeposit => moved_to_savings += tx.amount,
                TxKind::SavingsWithdrawal => taken_from_savings += tx.amount,
                // Money moving between your own places isn't spending or income.
                TxKind::Move => {}
                // Not income or spending: `loan_payments` is set aside instead.
                TxKind::LoanReceived | TxKind::LoanPayment => {}
                TxKind::Expense => {
                    spent += tx.amount;
                    expense_count += 1;
                    if tx.account.is_some() {
                        card_spent += tx.amount;
                    }
                    daily[(tx.date.day() - 1) as usize] += tx.amount;
                    if tx.subscription.is_some() || tx.installment.is_some() || is_large(tx.amount, plan) {
                        large_daily[(tx.date.day() - 1) as usize] += tx.amount;
                    }
                    if let Some(c) = by_category
                        .iter_mut()
                        .find(|c| c.category_id == tx.category_id)
                    {
                        c.spent += tx.amount;
                        c.count += 1;
                        match c.kind {
                            CategoryKind::Need => needs += tx.amount,
                            CategoryKind::Want => wants += tx.amount,
                        }
                    }
                }
            }
        }

        by_category.retain(|c| c.spent > 0 || c.budget > 0);
        by_category.sort_by(|a, b| {
            b.spent
                .cmp(&a.spent)
                .then(b.budget.cmp(&a.budget))
                .then(a.name.cmp(&b.name))
        });

        Self {
            month,
            timing,
            salary,
            extra_income,
            spent,
            savings_goal_pct: data.settings.savings_goal_pct,
            by_category,
            daily,
            needs,
            wants,
            expense_count,
            card_spent,
            moved_to_savings,
            taken_from_savings,
            card_payments,
            loan_payments,
            large_daily,
            upcoming_daily,
        }
    }

    pub fn days(&self) -> u32 {
        self.daily.len() as u32
    }

    pub fn income(&self) -> i64 {
        self.salary + self.extra_income
    }

    /// What the savings goal sets aside from this month's income.
    pub fn savings_target(&self) -> i64 {
        self.income() * self.savings_goal_pct as i64 / 100
    }

    /// The spending plan for the month: income minus the savings goal
    /// and loan payments.
    pub fn spendable(&self) -> i64 {
        (self.income() - self.savings_target() - self.loan_payments).max(0)
    }

    pub fn remaining(&self) -> i64 {
        self.spendable() - self.spent
    }

    /// Income left after spending and loan payments (negative means borrowing
    /// or eating into savings).
    pub fn net(&self) -> i64 {
        self.income() - self.spent - self.loan_payments
    }

    pub fn savings_rate(&self) -> f64 {
        if self.income() > 0 {
            self.net() as f64 / self.income() as f64
        } else {
            0.0
        }
    }

    pub fn total_budgets(&self) -> i64 {
        self.by_category.iter().map(|c| c.budget).sum()
    }

    /// Days counted as gone, including today for the current month.
    pub fn elapsed_days(&self) -> u32 {
        match self.timing {
            MonthTiming::Past => self.days(),
            MonthTiming::Current { today } => today,
            MonthTiming::Future => 0,
        }
    }

    /// Days still to fund, including today.
    pub fn days_left(&self) -> u32 {
        match self.timing {
            MonthTiming::Past => 0,
            MonthTiming::Current { today } => self.days() - today + 1,
            MonthTiming::Future => self.days(),
        }
    }

    pub fn spent_today(&self) -> i64 {
        match self.timing {
            MonthTiming::Current { today } => self.daily[(today - 1) as usize],
            _ => 0,
        }
    }

    /// Subscription charges and installment portions still to come this month.
    pub fn upcoming_total(&self) -> i64 {
        self.upcoming_daily.iter().sum()
    }

    /// Fixed payments (rent, a subscription…) made today. They come out of the
    /// plan, not out of today's allowance.
    fn fixed_today(&self) -> i64 {
        match self.timing {
            MonthTiming::Current { today } => self.large_daily[(today - 1) as usize],
            _ => 0,
        }
    }

    /// Spent today on day-to-day things.
    pub fn day_to_day_today(&self) -> i64 {
        self.spent_today() - self.fixed_today()
    }

    /// Even daily share of what's left once fixed payments made or still to
    /// come are set aside, worked out from the start of today so it doesn't
    /// shift as you log today's purchases.
    pub fn daily_allowance(&self) -> i64 {
        let left = self.days_left() as i64;
        if left == 0 {
            return 0;
        }
        let before_today = self.spent - self.day_to_day_today();
        ((self.spendable() - before_today - self.upcoming_total()).max(0)) / left
    }

    /// What can still be spent today while staying on plan (negative = over).
    pub fn left_today(&self) -> i64 {
        self.daily_allowance() - self.day_to_day_today()
    }

    /// Large one-off payments so far this month.
    pub fn large_spent(&self) -> i64 {
        self.large_daily.iter().sum()
    }

    /// Where spending "should" be at the end of each day: fixed payments on the
    /// day they're (or will be) paid, plus the rest of the plan spread evenly.
    pub fn even_pace(&self) -> Vec<i64> {
        let days = self.days() as i64;
        let spread = (self.spendable() - self.large_spent() - self.upcoming_total()).max(0);
        let mut fixed = 0;
        (1..=days)
            .map(|d| {
                let i = (d - 1) as usize;
                fixed += self.large_daily[i] + self.upcoming_daily[i];
                fixed + spread * d / days
            })
            .collect()
    }

    /// How much the plan expects to be used by the end of today.
    pub fn expected_by_now(&self) -> i64 {
        match self.elapsed_days() {
            0 => 0,
            n => self.even_pace()[(n - 1) as usize],
        }
    }

    /// Average day-to-day spending, leaving out large one-off payments.
    pub fn average_daily(&self) -> i64 {
        let elapsed = self.elapsed_days();
        if elapsed == 0 {
            0
        } else {
            (self.spent - self.large_spent()) / elapsed as i64
        }
    }

    /// Daily spending with large one-off payments taken out.
    pub fn day_to_day(&self) -> Vec<i64> {
        self.daily
            .iter()
            .zip(&self.large_daily)
            .map(|(d, l)| d - l)
            .collect()
    }

    /// What the plan allows per day once large one-offs are paid.
    pub fn planned_daily(&self) -> i64 {
        (self.spendable() - self.large_spent() - self.upcoming_total()).max(0) / self.days().max(1) as i64
    }

    /// Month-end spending if day-to-day spending continues at its current rate.
    pub fn projected_spend(&self) -> i64 {
        let remaining_days = (self.days() - self.elapsed_days()) as i64;
        self.spent + self.average_daily() * remaining_days + self.upcoming_total()
    }

    pub fn pace(&self) -> Pace {
        let plan = self.spendable();
        if plan > 0 && self.spent > plan {
            return Pace::Overspent;
        }
        let expected = self.expected_by_now();
        if expected <= 0 {
            return if self.spent > 0 && plan <= 0 {
                Pace::Overspent
            } else {
                Pace::OnTrack
            };
        }
        let ratio = self.spent as f64 / expected as f64;
        if ratio > 1.10 {
            Pace::Over
        } else if ratio < 0.90 {
            Pace::Under
        } else {
            Pace::OnTrack
        }
    }

    /// Spent so far as a share of the plan, and the share the plan expects by today.
    pub fn progress(&self) -> (f64, f64) {
        let plan = self.spendable();
        if plan <= 0 {
            return (0.0, 0.0);
        }
        (
            self.spent as f64 / plan as f64,
            self.expected_by_now() as f64 / plan as f64,
        )
    }

    /// Running total of spending, one value per day up to the last elapsed day.
    pub fn cumulative(&self) -> Vec<i64> {
        let mut acc = 0;
        self.daily
            .iter()
            .take(self.elapsed_days() as usize)
            .map(|d| {
                acc += d;
                acc
            })
            .collect()
    }

    /// Average spending on weekend days vs weekdays over elapsed days.
    pub fn weekend_vs_weekday(&self) -> (i64, i64) {
        let (mut we, mut we_n, mut wd, mut wd_n) = (0i64, 0i64, 0i64, 0i64);
        for day in 1..=self.elapsed_days() {
            let amount = self.daily[(day - 1) as usize];
            match self.month.day(day).weekday() {
                Weekday::Sat | Weekday::Sun => {
                    we += amount;
                    we_n += 1;
                }
                _ => {
                    wd += amount;
                    wd_n += 1;
                }
            }
        }
        (
            if we_n > 0 { we / we_n } else { 0 },
            if wd_n > 0 { wd / wd_n } else { 0 },
        )
    }
}

/// A payment counts as a large one-off when it's at least a fifth of the plan.
fn is_large(amount: i64, plan: i64) -> bool {
    plan > 0 && amount * 5 >= plan
}

/// Income and spending for a month, for the trend chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonthTotal {
    pub month: YearMonth,
    pub income: i64,
    pub spent: i64,
}

pub fn month_totals(data: &AppData, months: &[YearMonth]) -> Vec<MonthTotal> {
    months
        .iter()
        .map(|&m| {
            let (mut income, mut spent) = (0, 0);
            for t in data.transactions.iter().filter(|t| m.contains(t.date)) {
                match t.kind {
                    TxKind::Income => income += t.amount,
                    TxKind::Expense => spent += t.amount,
                    _ => {}
                }
            }
            let has_activity = income > 0 || spent > 0;
            MonthTotal {
                month: m,
                income: if has_activity {
                    income + data.salary_for(m)
                } else {
                    0
                },
                spent,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::TxInput;

    fn d(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
    }

    fn data_with(expenses: &[(u32, i64, u64)]) -> AppData {
        let mut data = AppData::default();
        data.settings.salary = 3_100_000; // 31,000.00
        data.settings.savings_goal_pct = 0;
        for &(day, amount, cat) in expenses {
            data.add_transaction(TxInput {
                kind: TxKind::Expense,
                amount,
                category_id: cat,
                date: d(day),
                note: String::new(),
                account: None,
                goal: None,
                debit: None,
                recipient: None,
            })
            .unwrap();
        }
        data
    }

    #[test]
    fn totals_and_categories() {
        let data = data_with(&[(1, 1000, 1), (2, 500, 5), (2, 300, 5)]);
        let s = MonthSummary::compute(&data, YearMonth::new(2026, 12), d(10));
        assert_eq!(s.spent, 1800);
        assert_eq!(s.needs, 1000);
        assert_eq!(s.wants, 800);
        assert_eq!(s.daily[1], 800);
        assert_eq!(s.by_category[0].category_id, 1);
        assert_eq!(s.by_category[1].count, 2);
        assert_eq!(s.by_category.len(), 2);
    }

    #[test]
    fn allowance_ignores_todays_spending() {
        // 31,000 over 31 days = 1,000/day. Nothing spent before the 10th.
        let data = data_with(&[(10, 40_000, 2)]);
        let s = MonthSummary::compute(&data, YearMonth::new(2026, 12), d(10));
        assert_eq!(s.days_left(), 22);
        assert_eq!(s.daily_allowance(), 3_100_000 / 22);
        assert_eq!(s.left_today(), 3_100_000 / 22 - 40_000);
    }

    #[test]
    fn rent_paid_today_leaves_todays_allowance() {
        let data = data_with(&[(10, 900_000, 1), (10, 40_000, 2)]);
        let s = MonthSummary::compute(&data, YearMonth::new(2026, 12), d(10));
        assert_eq!(s.day_to_day_today(), 40_000);
        assert_eq!(s.daily_allowance(), 2_200_000 / 22);
        assert_eq!(s.left_today(), 60_000);
    }

    #[test]
    fn pace_classification() {
        let month = YearMonth::new(2026, 12);
        let daily = |amount: i64| data_with(&(1..=10).map(|d| (d, amount, 2)).collect::<Vec<_>>());
        // Even pace by day 10 is 10,000.00 (1,000.00 a day).
        assert_eq!(
            MonthSummary::compute(&daily(100_000), month, d(10)).pace(),
            Pace::OnTrack
        );
        assert_eq!(
            MonthSummary::compute(&daily(150_000), month, d(10)).pace(),
            Pace::Over
        );
        assert_eq!(
            MonthSummary::compute(&daily(20_000), month, d(10)).pace(),
            Pace::Under
        );
        let blown = data_with(&[(5, 3_200_000, 2)]);
        assert_eq!(
            MonthSummary::compute(&blown, month, d(10)).pace(),
            Pace::Overspent
        );
    }

    #[test]
    fn projection_and_timing() {
        let data = data_with(&[(1, 10_000, 2), (2, 10_000, 2)]);
        let s = MonthSummary::compute(&data, YearMonth::new(2026, 12), d(2));
        assert_eq!(s.projected_spend(), 310_000);
        let past = MonthSummary::compute(
            &data,
            YearMonth::new(2026, 12),
            NaiveDate::from_ymd_opt(2027, 1, 5).unwrap(),
        );
        assert_eq!(past.timing, MonthTiming::Past);
        assert_eq!(past.days_left(), 0);
        assert_eq!(past.daily_allowance(), 0);
        assert_eq!(past.cumulative().len(), 31);
    }

    #[test]
    fn rent_is_a_commitment_not_a_daily_rate() {
        // Plan 31,000; rent 12,000 on the 1st, then 200/day.
        let mut spends = vec![(1, 1_200_000, 1)];
        for day in 1..=10 {
            spends.push((day, 20_000, 2));
        }
        let data = data_with(&spends);
        let s = MonthSummary::compute(&data, YearMonth::new(2026, 12), d(10));
        assert_eq!(s.large_spent(), 1_200_000);
        assert_eq!(s.average_daily(), 20_000);
        assert_eq!(s.projected_spend(), 1_200_000 + 20_000 * 31);
        // Expected by day 10: rent + 10/31 of the remaining 19,000.
        assert_eq!(s.expected_by_now(), 1_200_000 + 1_900_000 * 10 / 31);
        assert_eq!(s.pace(), Pace::Under);
        assert_eq!(*s.even_pace().last().unwrap(), s.spendable());
        assert_eq!(s.day_to_day()[0], 20_000);
        assert_eq!(s.planned_daily(), 1_900_000 / 31);
    }

    #[test]
    fn savings_goal_reduces_plan() {
        let mut data = data_with(&[]);
        data.settings.savings_goal_pct = 20;
        let s = MonthSummary::compute(&data, YearMonth::new(2026, 12), d(1));
        assert_eq!(s.savings_target(), 620_000);
        assert_eq!(s.spendable(), 2_480_000);
    }

    #[test]
    fn weekend_split() {
        // Dec 5 and 6, 2026 are Saturday and Sunday.
        let data = data_with(&[(5, 6000, 4), (6, 6000, 4), (7, 1000, 2)]);
        let s = MonthSummary::compute(&data, YearMonth::new(2026, 12), d(7));
        let (we, wd) = s.weekend_vs_weekday();
        assert_eq!(we, 6000);
        assert_eq!(wd, 200);
    }

    #[test]
    fn trend_skips_empty_months() {
        let data = data_with(&[(3, 5000, 1)]);
        let totals = month_totals(&data, &YearMonth::new(2026, 12).trailing(2));
        assert_eq!(totals[0].income, 0);
        assert_eq!(totals[1].income, 3_100_000);
        assert_eq!(totals[1].spent, 5000);
    }
}
