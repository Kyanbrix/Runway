//! When the salary is expected, and when it really arrived.
//!
//! Payday moves: companies pay early before weekends and holidays. So the
//! paydays of the salary account ([`DebitAccount::paydays`]) only give an
//! estimate, and the salary reaches the balance once the user says it arrived
//! ([`AppData::salary_arrived`]) or a bank statement shows it. Paydays before
//! [`DebitAccount::confirm_salary_from`] were counted by date alone and stay so.

use chrono::{Datelike, Duration, NaiveDate, Weekday};
use serde::{Deserialize, Serialize};

use crate::debit::DebitAccount;
use crate::model::{AppData, DataError};
use crate::month::YearMonth;

/// The payday that means "the day before the month ends": the 29th, or the
/// 30th in a month with 31 days.
pub const DAY_BEFORE_MONTH_END: u8 = 29;
/// How long before the earliest expected day to start asking.
const ASK_DAYS_BEFORE: i64 = 3;

/// A salary that arrived.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SalaryReceipt {
    pub id: u64,
    /// The debit card it went to.
    pub account: u64,
    /// Which payday it was: the month, and 0 or 1 within it.
    pub month: YearMonth,
    pub nth: u8,
    pub date: NaiveDate,
    /// What arrived (0 = this pay never came).
    pub amount: i64,
    /// What was expected then.
    pub expected: i64,
    /// Already part of the balance the user copied from the bank that day.
    #[serde(default)]
    pub in_balance: bool,
}

/// A payday still to come, or to be confirmed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpectedSalary {
    pub account: u64,
    pub month: YearMonth,
    pub nth: u8,
    pub earliest: NaiveDate,
    pub latest: NaiveDate,
    pub amount: i64,
}

fn easter(year: i32) -> NaiveDate {
    let (a, b, c) = (year % 19, year / 100, year % 100);
    let h = (19 * a + b - b / 4 - (b - (b + 8) / 25 + 1) / 3 + 15) % 30;
    let l = (32 + 2 * (b % 4) + 2 * (c / 4) - h - c % 4) % 7;
    let m = (a + 11 * h + 22 * l) / 451;
    let n = h + l - 7 * m + 114;
    NaiveDate::from_ymd_opt(year, (n / 31) as u32, (n % 31 + 1) as u32).expect("Easter is a valid date")
}

/// Philippine holidays with a known date. Eid and Chinese New Year are
/// proclaimed each year, so they aren't here.
fn is_holiday(d: NaiveDate) -> bool {
    const FIXED: [(u32, u32); 12] =
        [(1, 1), (4, 9), (5, 1), (6, 12), (8, 21), (11, 1), (11, 30), (12, 8), (12, 24), (12, 25), (12, 30), (12, 31)];
    let last_monday_of_august = d.month() == 8 && d.weekday() == Weekday::Mon && d.day() > 24;
    let holy_week = (1..=3).contains(&(easter(d.year()) - d).num_days());
    FIXED.contains(&(d.month(), d.day())) || last_monday_of_august || holy_week
}

fn working_day_on_or_before(mut d: NaiveDate) -> NaiveDate {
    while matches!(d.weekday(), Weekday::Sat | Weekday::Sun) || is_holiday(d) {
        d -= Duration::days(1);
    }
    d
}

/// The days a payday can be expected on: (earliest, latest).
fn expected_days(payday: u8, month: YearMonth) -> (NaiveDate, NaiveDate) {
    let usual = if payday == DAY_BEFORE_MONTH_END { month.day(month.days() - 1) } else { month.day(payday as u32) };
    let latest = working_day_on_or_before(usual);
    (working_day_on_or_before(latest - Duration::days(1)), latest)
}

impl DebitAccount {
    /// Counted by date alone, from before Runway asked.
    pub(crate) fn counted_by_date(&self, payday: NaiveDate) -> bool {
        self.confirm_salary_from.is_none_or(|from| payday < from)
    }
}

impl AppData {
    pub(crate) fn salary_receipt(&self, month: YearMonth, nth: usize) -> Option<&SalaryReceipt> {
        self.salary_receipts.iter().find(|r| r.month == month && r.nth as usize == nth)
    }

    /// Paydays not confirmed yet, in order, up to the end of `last`.
    pub(crate) fn unconfirmed_salaries(&self, last: YearMonth) -> Vec<ExpectedSalary> {
        let Some(account) = self.payday_account() else { return Vec::new() };
        let Some(from) = account.confirm_salary_from.filter(|_| self.settings.salary > 0) else { return Vec::new() };
        let amounts = account.payday_amounts(self.settings.salary);
        let mut codes = account.paydays.clone();
        codes.sort_unstable();
        let mut out = Vec::new();
        let mut month = YearMonth::of(from);
        while month <= last {
            for (nth, day) in account.payday_days(month).into_iter().enumerate() {
                if account.counted_by_date(day) || self.salary_receipt(month, nth).is_some() {
                    continue;
                }
                let (earliest, latest) = expected_days(codes[nth], month);
                out.push(ExpectedSalary { account: account.id, month, nth: nth as u8, earliest, latest, amount: amounts[nth] });
            }
            month = month.next();
        }
        out
    }

    /// The next payday that isn't late.
    pub fn next_salary(&self, today: NaiveDate) -> Option<ExpectedSalary> {
        let account = self.payday_account().filter(|_| self.settings.salary > 0)?;
        if account.confirm_salary_from.is_some() {
            let last = YearMonth::of(today).next().next();
            return self.unconfirmed_salaries(last).into_iter().find(|s| s.latest >= today);
        }
        let day = account.next_payday(today)?;
        let month = YearMonth::of(day);
        let nth = account.payday_days(month).iter().position(|d| *d == day)?;
        let amount = account.payday_amounts(self.settings.salary)[nth];
        Some(ExpectedSalary { account: account.id, month, nth: nth as u8, earliest: day, latest: day, amount })
    }

    /// The payday to ask about: near, or past and never confirmed.
    pub fn salary_to_confirm(&self, today: NaiveDate) -> Option<ExpectedSalary> {
        self.unconfirmed_salaries(YearMonth::of(today).next())
            .into_iter()
            .find(|s| today >= s.earliest - Duration::days(ASK_DAYS_BEFORE))
    }

    /// Whether [`AppData::ask_for_salaries`] has something to do.
    pub fn counts_salary_by_date(&self) -> bool {
        self.payday_account().is_some_and(|a| a.confirm_salary_from.is_none())
    }

    /// From tomorrow's paydays on, the salary only counts once it's confirmed.
    pub fn ask_for_salaries(&mut self, today: NaiveDate) {
        for a in self.debit_accounts.iter_mut().filter(|a| !a.paydays.is_empty() && a.confirm_salary_from.is_none()) {
            a.confirm_salary_from = today.succ_opt();
        }
    }

    /// Records that a salary arrived on `date`. `in_balance`: the account's
    /// balance was copied from the bank that same day and already has it.
    pub fn salary_arrived(
        &mut self,
        pay: ExpectedSalary,
        date: NaiveDate,
        amount: i64,
        in_balance: bool,
    ) -> Result<u64, DataError> {
        if amount < 0 {
            return Err(DataError::InvalidAmount);
        }
        if self.debit_account(pay.account).is_none() || self.salary_receipt(pay.month, pay.nth as usize).is_some() {
            return Err(DataError::NotFound);
        }
        let id = self.take_id();
        self.salary_receipts.push(SalaryReceipt {
            id,
            account: pay.account,
            month: pay.month,
            nth: pay.nth,
            date,
            amount,
            expected: pay.amount,
            in_balance,
        });
        Ok(id)
    }

    /// Takes a confirmation back: Runway asks again.
    pub fn undo_salary(&mut self, id: u64) {
        self.salary_receipts.retain(|r| r.id != id);
    }

    /// The month's pay: the salary in Settings, corrected by what really arrived.
    pub fn salary_for(&self, month: YearMonth) -> i64 {
        let difference: i64 = self.salary_receipts.iter().filter(|r| r.month == month).map(|r| r.amount - r.expected).sum();
        (self.settings.salary + difference).max(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::MonthSummary;
    use crate::debit::{AccountKind, DebitInput, debit_balance_expected, debit_balance_on, debit_status};
    use crate::today::SpendToday;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    /// 45,000 a month on the 14th and the day before the month ends; asked
    /// from Dec 22, 2026. Balance 10,000 on Dec 20.
    fn setup() -> (AppData, u64) {
        let mut data = AppData::default();
        data.settings.salary = 4_500_000;
        data.settings.savings_goal_pct = 0;
        let input = DebitInput { name: "UnionBank".into(), paydays: vec![14, 29], kind: AccountKind::Bank };
        let id = data.add_debit(input, 1_000_000, d(2026, 12, 20)).unwrap();
        data.ask_for_salaries(d(2026, 12, 22));
        (data, id)
    }

    fn balance(data: &AppData, id: u64, date: NaiveDate) -> i64 {
        debit_balance_on(data, data.debit_account(id).unwrap(), date)
    }

    #[test]
    fn expected_days_avoid_weekends_and_holidays() {
        let days = |code, y, m| expected_days(code, YearMonth::new(y, m));
        // Dec 30 is Rizal Day.
        assert_eq!(days(29, 2026, 12), (d(2026, 12, 28), d(2026, 12, 29)));
        // 31 days: the 30th. 30 days: the 29th. 28 days: the 27th, a Saturday.
        assert_eq!(days(29, 2027, 3).1, d(2027, 3, 30));
        assert_eq!(days(29, 2027, 4).1, d(2027, 4, 29));
        assert_eq!(days(29, 2027, 2), (d(2027, 2, 25), d(2027, 2, 26)));
        // The 14th; on a Sunday it's Friday the 12th, which is a holiday in June.
        assert_eq!(days(14, 2027, 1), (d(2027, 1, 13), d(2027, 1, 14)));
        assert_eq!(days(14, 2026, 11).1, d(2026, 11, 13));
        assert_eq!(days(14, 2026, 6).1, d(2026, 6, 11));
    }

    #[test]
    fn holy_week_moves_with_easter() {
        assert_eq!(easter(2026), d(2026, 4, 5));
        assert_eq!(easter(2027), d(2027, 3, 28));
        assert!(is_holiday(d(2027, 3, 26)) && !is_holiday(d(2027, 3, 24)));
        // Good Friday, April 14, 2028.
        assert_eq!(expected_days(14, YearMonth::new(2028, 4)).1, d(2028, 4, 12));
    }

    #[test]
    fn salary_counts_only_once_it_arrived() {
        let (mut data, id) = setup();
        assert_eq!(data.salary_to_confirm(d(2026, 12, 24)), None);
        let pay = data.salary_to_confirm(d(2026, 12, 25)).unwrap();
        assert_eq!((pay.earliest, pay.latest, pay.amount), (d(2026, 12, 28), d(2026, 12, 29), 2_250_000));
        // Late and not confirmed: not counted, still asked.
        assert_eq!(balance(&data, id, d(2027, 1, 3)), 1_000_000);
        assert_eq!(data.salary_to_confirm(d(2027, 1, 3)), Some(pay));

        let receipt = data.salary_arrived(pay, d(2026, 12, 28), 2_250_000, false).unwrap();
        assert_eq!(balance(&data, id, d(2026, 12, 27)), 1_000_000);
        assert_eq!(balance(&data, id, d(2026, 12, 28)), 3_250_000);
        assert_eq!(data.salary_to_confirm(d(2026, 12, 29)), None);
        assert_eq!(data.next_salary(d(2026, 12, 28)).unwrap().latest, d(2027, 1, 14));
        assert!(data.salary_arrived(pay, d(2026, 12, 29), 2_250_000, false).is_err());
        let status = debit_status(&data, data.debit_account(id).unwrap(), d(2026, 12, 28), YearMonth::new(2026, 12));
        // The first half of December was counted by date.
        assert_eq!(status.month_in, 4_500_000);

        data.undo_salary(receipt);
        assert_eq!(balance(&data, id, d(2026, 12, 29)), 1_000_000);
        assert_eq!(data.salary_to_confirm(d(2026, 12, 29)), Some(pay));
    }

    #[test]
    fn a_balance_copied_from_the_bank_may_have_it_already() {
        let (mut data, id) = setup();
        data.set_debit_balance(id, 3_300_000, d(2026, 12, 28)).unwrap();
        let pay = data.salary_to_confirm(d(2026, 12, 28)).unwrap();
        let mut earlier = data.clone();
        earlier.salary_arrived(pay, d(2026, 12, 26), 2_250_000, false).unwrap();
        assert_eq!(balance(&earlier, id, d(2026, 12, 28)), 3_300_000);
        let mut included = data.clone();
        included.salary_arrived(pay, d(2026, 12, 28), 2_250_000, true).unwrap();
        assert_eq!(balance(&included, id, d(2026, 12, 28)), 3_300_000);
        data.salary_arrived(pay, d(2026, 12, 28), 2_250_000, false).unwrap();
        assert_eq!(balance(&data, id, d(2026, 12, 28)), 5_550_000);
        // Copying the balance again takes it in.
        data.set_debit_balance(id, 5_500_000, d(2026, 12, 28)).unwrap();
        assert_eq!(balance(&data, id, d(2026, 12, 28)), 5_500_000);
    }

    #[test]
    fn a_different_amount_changes_the_months_pay() {
        let (mut data, _) = setup();
        let today = d(2026, 12, 28);
        let december = YearMonth::new(2026, 12);
        let pay = data.salary_to_confirm(today).unwrap();
        data.salary_arrived(pay, today, 6_750_000, false).unwrap();
        assert_eq!(data.salary_for(december), 9_000_000);
        assert_eq!(MonthSummary::compute(&data, december, today).income(), 9_000_000);
        assert_eq!(data.salary_for(december.next()), 4_500_000);
    }

    #[test]
    fn the_limit_plans_for_the_later_day() {
        let (mut data, _) = setup();
        let t = SpendToday::compute(&data, d(2026, 12, 22));
        assert_eq!((t.until, t.payday_from), (d(2026, 12, 29), Some(d(2026, 12, 28))));
        assert_eq!(t.limit, 1_000_000 / 7);
        assert!(t.detail(crate::money::PESO).ends_with(
            "That makes your money last until Dec 29. Your salary may come as early as Dec 28."
        ));
        let pay = data.salary_to_confirm(d(2026, 12, 28)).unwrap();
        data.salary_arrived(pay, d(2026, 12, 28), 2_250_000, false).unwrap();
        assert_eq!(SpendToday::compute(&data, d(2026, 12, 28)).until, d(2027, 1, 14));
    }

    #[test]
    fn projections_expect_the_coming_salary() {
        let (data, id) = setup();
        let account = data.debit_account(id).unwrap();
        let on = |today, date| debit_balance_expected(&data, account, today, date);
        assert_eq!(on(d(2026, 12, 22), d(2026, 12, 28)), 1_000_000);
        assert_eq!(on(d(2026, 12, 22), d(2027, 1, 5)), 3_250_000);
        // Late: no longer counted on.
        assert_eq!(on(d(2026, 12, 30), d(2027, 1, 5)), 1_000_000);
    }
}
