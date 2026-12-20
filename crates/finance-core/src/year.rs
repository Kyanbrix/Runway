//! A whole year's spending by category: the Year page's donut and list, and
//! the purchases behind each category.

use chrono::{Datelike, NaiveDate};

use crate::model::{AppData, Transaction, TxKind};

/// One category's spending over a year.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YearCategory {
    pub category_id: u64,
    pub name: String,
    pub color_slot: Option<u8>,
    pub spent: i64,
    /// Number of purchases.
    pub count: usize,
}

/// A year's spending, categories largest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YearSpend {
    pub year: i32,
    pub total: i64,
    /// Months of the year being averaged over: those that have started (all 12
    /// for past years, months to date for the current year, none for future
    /// years), counted from when the first transaction was recorded if that
    /// was during this year.
    pub months: u32,
    pub categories: Vec<YearCategory>,
}

impl YearSpend {
    /// Average spending per month so far, if any month has started.
    pub fn monthly_average(&self) -> Option<i64> {
        (self.months > 0).then(|| self.total / self.months as i64)
    }

    /// `spent` as a share of the year's total, 0..=1.
    pub fn share(&self, spent: i64) -> f64 {
        if self.total > 0 { spent as f64 / self.total as f64 } else { 0.0 }
    }
}

/// Expenses (sends included) dated in `year`, by category. Transfers never count.
pub fn year_spending(data: &AppData, year: i32, today: NaiveDate) -> YearSpend {
    let mut categories: Vec<YearCategory> = Vec::new();
    for t in data.transactions.iter().filter(|t| is_purchase_in(t, year)) {
        match categories.iter_mut().find(|c| c.category_id == t.category_id) {
            Some(c) => {
                c.spent += t.amount;
                c.count += 1;
            }
            None => {
                let category = data.category(t.category_id);
                categories.push(YearCategory {
                    category_id: t.category_id,
                    name: category.map(|c| c.name.clone()).unwrap_or_else(|| "Other".into()),
                    color_slot: category.and_then(|c| c.color_slot),
                    spent: t.amount,
                    count: 1,
                });
            }
        }
    }
    categories.sort_by(|a, b| b.spent.cmp(&a.spent).then_with(|| a.name.cmp(&b.name)));
    // Months counted for the average: from January, or from the month the
    // first transaction was recorded if that was during this year, to
    // December (past years) or this month (the current year).
    let last = match year.cmp(&today.year()) {
        std::cmp::Ordering::Less => 12,
        std::cmp::Ordering::Equal => today.month(),
        std::cmp::Ordering::Greater => 0,
    };
    let first = data
        .transactions
        .iter()
        .map(|t| t.date)
        .min()
        .filter(|d| d.year() == year)
        .map_or(1, |d| d.month());
    let months = (last + 1).saturating_sub(first);
    YearSpend { year, total: categories.iter().map(|c| c.spent).sum(), months, categories }
}

fn is_purchase_in(t: &Transaction, year: i32) -> bool {
    t.kind == TxKind::Expense && t.date.year() == year
}

/// One category's purchases in `year`, newest first.
pub fn year_purchases(data: &AppData, year: i32, category_id: u64) -> Vec<Transaction> {
    let mut list: Vec<Transaction> = data
        .transactions
        .iter()
        .filter(|t| is_purchase_in(t, year) && t.category_id == category_id)
        .cloned()
        .collect();
    list.sort_by_key(|t| std::cmp::Reverse((t.date, t.id)));
    list
}

/// The year of the oldest transaction, or this year when there are none.
pub fn first_year(data: &AppData, today: NaiveDate) -> i32 {
    data.transactions.iter().map(|t| t.date.year()).min().unwrap_or(today.year()).min(today.year())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{CategoryKind, TxInput};

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn add(data: &mut AppData, kind: TxKind, amount: i64, cat: u64, date: NaiveDate) -> u64 {
        data.add_transaction(TxInput {
            kind,
            amount,
            category_id: cat,
            date,
            note: String::new(),
            account: None,
            goal: None,
            debit: None,
            recipient: None,
        })
        .unwrap()
    }

    /// Two categories, no transactions.
    fn base() -> (AppData, u64, u64) {
        let mut data = AppData::default().normalize();
        let food = data.add_category("Food", CategoryKind::Need).unwrap();
        let fun = data.add_category("Fun", CategoryKind::Want).unwrap();
        (data, food, fun)
    }

    #[test]
    fn counts_only_expenses_in_the_year() {
        let (mut data, food, _) = base();
        let fund = data.add_savings("Fund", 0).unwrap();
        add(&mut data, TxKind::Expense, 100, food, d(2025, 12, 31));
        add(&mut data, TxKind::Expense, 200, food, d(2026, 1, 1));
        add(&mut data, TxKind::Expense, 300, food, d(2026, 12, 31));
        add(&mut data, TxKind::Income, 9_000, food, d(2026, 6, 1));
        data.add_transaction(TxInput {
            kind: TxKind::SavingsDeposit,
            amount: 5_000,
            category_id: 0,
            date: d(2026, 6, 2),
            note: String::new(),
            account: Some(fund),
            goal: None,
            debit: None,
            recipient: None,
        })
        .unwrap();
        let y = year_spending(&data, 2026, d(2026, 12, 31));
        assert_eq!(y.total, 500);
        assert_eq!(y.categories.len(), 1);
        assert_eq!((y.categories[0].category_id, y.categories[0].spent, y.categories[0].count), (food, 500, 2));
        assert_eq!(year_spending(&data, 2025, d(2026, 12, 31)).total, 100);
    }

    #[test]
    fn categories_sorted_largest_first_without_empty_ones() {
        let (mut data, food, fun) = base();
        add(&mut data, TxKind::Expense, 100, food, d(2026, 2, 1));
        add(&mut data, TxKind::Expense, 700, fun, d(2026, 3, 1));
        let y = year_spending(&data, 2026, d(2026, 12, 20));
        let names: Vec<&str> = y.categories.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["Fun", "Food"]);
        assert!((y.share(700) - 0.875).abs() < 1e-9);
        assert_eq!(YearSpend { year: 2026, total: 0, months: 1, categories: vec![] }.share(5), 0.0);
    }

    #[test]
    fn average_uses_months_to_date() {
        let (mut data, food, _) = base();
        // Tracking started long before these years.
        add(&mut data, TxKind::Income, 1, food, d(2024, 6, 1));
        add(&mut data, TxKind::Expense, 1_200, food, d(2026, 2, 1));
        let y = year_spending(&data, 2026, d(2026, 12, 20));
        assert_eq!((y.months, y.monthly_average()), (12, Some(100)));
        let y = year_spending(&data, 2026, d(2026, 3, 5));
        assert_eq!((y.months, y.monthly_average()), (3, Some(400)));
        assert_eq!(year_spending(&data, 2025, d(2026, 3, 5)).months, 12);
        assert_eq!(year_spending(&data, 2027, d(2026, 3, 5)).monthly_average(), None);
    }

    #[test]
    fn average_starts_when_tracking_started() {
        let (mut data, food, _) = base();
        // Started using Runway in October 2025 (income counts as the start too).
        add(&mut data, TxKind::Income, 1, food, d(2025, 10, 15));
        add(&mut data, TxKind::Expense, 900, food, d(2025, 11, 2));
        add(&mut data, TxKind::Expense, 1_200, food, d(2026, 2, 1));
        // Past year: Oct..Dec = 3 months.
        let y = year_spending(&data, 2025, d(2026, 3, 5));
        assert_eq!((y.months, y.monthly_average()), (3, Some(300)));
        // Later years count from January as before.
        assert_eq!(year_spending(&data, 2026, d(2026, 3, 5)).months, 3);
        // Current year that started mid-year: Oct..Dec today = 3 months.
        let y = year_spending(&data, 2025, d(2025, 12, 20));
        assert_eq!(y.months, 3);
    }

    #[test]
    fn purchases_newest_first_for_one_category() {
        let (mut data, food, fun) = base();
        let a = add(&mut data, TxKind::Expense, 1, food, d(2026, 2, 1));
        let b = add(&mut data, TxKind::Expense, 2, food, d(2026, 5, 1));
        let c = add(&mut data, TxKind::Expense, 3, food, d(2026, 5, 1));
        add(&mut data, TxKind::Expense, 4, fun, d(2026, 6, 1));
        add(&mut data, TxKind::Expense, 5, food, d(2025, 6, 1));
        let ids: Vec<u64> = year_purchases(&data, 2026, food).iter().map(|t| t.id).collect();
        assert_eq!(ids, [c, b, a]);
    }

    #[test]
    fn first_year_is_the_oldest_transaction() {
        let (mut data, food, _) = base();
        assert_eq!(first_year(&data, d(2026, 12, 20)), 2026);
        add(&mut data, TxKind::Expense, 1, food, d(2026, 2, 1));
        add(&mut data, TxKind::Income, 1, food, d(2024, 7, 1));
        assert_eq!(first_year(&data, d(2026, 12, 20)), 2024);
    }
}
