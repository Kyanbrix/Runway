use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};

/// A calendar month, the unit every budget is planned in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct YearMonth {
    pub year: i32,
    /// 1..=12
    pub month: u32,
}

const MONTH_NAMES: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

impl YearMonth {
    pub fn new(year: i32, month: u32) -> Self {
        assert!((1..=12).contains(&month), "month out of range: {month}");
        Self { year, month }
    }

    pub fn of(date: NaiveDate) -> Self {
        Self {
            year: date.year(),
            month: date.month(),
        }
    }

    pub fn first_day(self) -> NaiveDate {
        NaiveDate::from_ymd_opt(self.year, self.month, 1).expect("valid month")
    }

    pub fn days(self) -> u32 {
        let next = self.next().first_day();
        (next - self.first_day()).num_days() as u32
    }

    pub fn day(self, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(self.year, self.month, day.clamp(1, self.days()))
            .expect("valid day")
    }

    pub fn next(self) -> Self {
        if self.month == 12 {
            Self::new(self.year + 1, 1)
        } else {
            Self::new(self.year, self.month + 1)
        }
    }

    pub fn prev(self) -> Self {
        if self.month == 1 {
            Self::new(self.year - 1, 12)
        } else {
            Self::new(self.year, self.month - 1)
        }
    }

    /// The month `n` months later (earlier when `n` is negative).
    pub fn add_months(self, n: i32) -> Self {
        let index = self.year * 12 + self.month as i32 - 1 + n;
        Self::new(index.div_euclid(12), index.rem_euclid(12) as u32 + 1)
    }

    pub fn contains(self, date: NaiveDate) -> bool {
        date.year() == self.year && date.month() == self.month
    }

    pub fn name(self) -> &'static str {
        MONTH_NAMES[(self.month - 1) as usize]
    }

    pub fn short_name(self) -> &'static str {
        &MONTH_NAMES[(self.month - 1) as usize][..3]
    }

    /// "December 2026"
    pub fn label(self) -> String {
        format!("{} {}", self.name(), self.year)
    }

    /// The `n` months ending with (and including) `self`, oldest first.
    pub fn trailing(self, n: usize) -> Vec<YearMonth> {
        let mut out = Vec::with_capacity(n);
        let mut m = self;
        for _ in 0..n {
            out.push(m);
            m = m.prev();
        }
        out.reverse();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_in_month_handles_leap_years() {
        assert_eq!(YearMonth::new(2024, 2).days(), 29);
        assert_eq!(YearMonth::new(2026, 2).days(), 28);
        assert_eq!(YearMonth::new(2026, 12).days(), 31);
        assert_eq!(YearMonth::new(2026, 4).days(), 30);
    }

    #[test]
    fn navigation_wraps_years() {
        assert_eq!(YearMonth::new(2026, 12).next(), YearMonth::new(2027, 1));
        assert_eq!(YearMonth::new(2026, 1).prev(), YearMonth::new(2025, 12));
    }

    #[test]
    fn trailing_is_oldest_first() {
        let t = YearMonth::new(2026, 2).trailing(3);
        assert_eq!(
            t,
            vec![
                YearMonth::new(2025, 12),
                YearMonth::new(2026, 1),
                YearMonth::new(2026, 2)
            ]
        );
    }

    #[test]
    fn day_clamps() {
        assert_eq!(
            YearMonth::new(2026, 2).day(31),
            NaiveDate::from_ymd_opt(2026, 2, 28).unwrap()
        );
    }
}
