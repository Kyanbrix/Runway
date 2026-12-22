//! "Can I spend today, and with which money?": the Overview's first card.
//!
//! The day's limit is the lower of two amounts: the plan's share for the day
//! ([`MonthSummary::daily_allowance`]), and what the debit cards and e-wallets
//! can cover per day until the next payday once the bills due by then are kept
//! aside. Debit comes first; a credit card is only fine to use while the money
//! in the accounts covers everything already owed on cards.

use chrono::{Duration, NaiveDate};

use crate::accounts::card_statuses;
use crate::loans::unpaid;
use crate::analysis::MonthSummary;
use crate::debit::{AccountKind, debit_balance_on};
use crate::model::{AppData, TxKind};
use crate::money::Currency;
use crate::month::YearMonth;

/// How far ahead bills are kept aside when no payday is set.
const DAYS_WITHOUT_PAYDAY: i64 = 30;
/// Below this an amount isn't worth calling money to spend.
const ONE_PESO: i64 = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitedBy {
    /// The monthly plan (income minus the savings goal).
    Plan,
    /// What's in the accounts has to last until payday.
    Accounts,
}

/// Money in an account that a bill needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    /// The credit card, loan or subscription.
    pub name: String,
    pub amount: i64,
    pub due: NaiveDate,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountToUse {
    pub id: u64,
    pub name: String,
    pub kind: AccountKind,
    pub balance: i64,
    /// Left once the bills in `kept` are paid.
    pub free: i64,
    pub kept: Vec<Kept>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardUse {
    Fine,
    Overdue,
    NearLimit,
    /// The accounts don't hold enough for what's already owed on cards.
    NotCovered,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardToUse {
    pub id: u64,
    pub pay_later: bool,
    pub name: String,
    pub owed: i64,
    /// The next bill, or the overdue one.
    pub bill: i64,
    pub due: NaiveDate,
    pub verdict: CardUse,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpendToday {
    /// Income is set, so there's a plan to spend from.
    pub has_plan: bool,
    /// Day-to-day spending so far today (not rent, subscriptions…).
    pub spent: i64,
    pub limit: i64,
    /// `limit - spent`; negative when over.
    pub left: i64,
    pub limited_by: LimitedBy,
    /// Tomorrow's limit if nothing more is spent today.
    pub tomorrow: i64,
    /// The accounts have to last until this day.
    pub until: NaiveDate,
    /// `until` is the next payday (else just 30 days ahead).
    pub until_payday: bool,
    /// The salary can come as early as this, before `until`.
    pub payday_from: Option<NaiveDate>,
    /// Bills due by `until` that the accounts can't cover.
    pub short: i64,
    /// How far over plan the month is heading (0 = within plan).
    pub over_plan: i64,
    /// The one to use first is first.
    pub accounts: Vec<AccountToUse>,
    pub cards: Vec<CardToUse>,
    /// A loan payment that was missed.
    pub late_loan: Option<Kept>,
}

struct BillToKeep {
    kept: Kept,
    /// The account it's charged to, when known.
    account: Option<u64>,
}

impl SpendToday {
    pub fn compute(data: &AppData, today: NaiveDate) -> Self {
        let month = YearMonth::of(today);
        let summary = MonthSummary::compute(data, month, today);
        // Plans for the later day, so an early salary is a nice surprise.
        let salary = data.next_salary(today);
        let until = salary.map(|s| s.latest).unwrap_or(today + Duration::days(DAYS_WITHOUT_PAYDAY));
        let days = (until - today).num_days().max(1);

        let cards = card_statuses(data, today, month);
        let mut bills = Vec::new();
        for c in &cards {
            // The next bill includes whatever is overdue.
            let overdue = c.overdue.map_or(0, |(_, unpaid)| unpaid);
            let next = if c.next_due <= until { c.amount_due } else { 0 };
            let amount = next.max(overdue).min(c.balance);
            if amount > 0 {
                let due = c.overdue.map_or(c.next_due, |(due, _)| due);
                bills.push(BillToKeep { kept: Kept { name: c.name.clone(), amount, due }, account: None });
            }
        }
        let card_bills: i64 = bills.iter().map(|b| b.kept.amount).sum();
        let mut late_loan: Option<Kept> = None;
        for l in &data.loans {
            let due: Vec<_> = unpaid(data, l).into_iter().filter(|(due, _)| *due <= until).collect();
            let Some((first, _)) = due.first().copied() else { continue };
            let kept = Kept { name: l.name.clone(), amount: due.iter().map(|(_, a)| a).sum(), due: first };
            let late: i64 = due.iter().filter(|(d, _)| *d < today).map(|(_, a)| a).sum();
            if late > 0 && late_loan.as_ref().is_none_or(|x| first < x.due) {
                late_loan = Some(Kept { amount: late, ..kept.clone() });
            }
            bills.push(BillToKeep { kept, account: None });
        }
        let mut m = month;
        while m <= YearMonth::of(until) {
            for charge in data.upcoming_charges(m, today).into_iter().filter(|c| c.date <= until) {
                if let Some(sub) = data.subscription(charge.subscription_id)
                    && sub.debit.is_some()
                {
                    let kept = Kept { name: sub.name.clone(), amount: charge.amount, due: charge.date };
                    bills.push(BillToKeep { kept, account: sub.debit });
                }
            }
            m = m.next();
        }

        let (accounts, short) = keep_for_bills(data, today, bills);
        let free: i64 = accounts.iter().map(|a| a.free).sum();

        // Each day's share is worked out from what there was this morning, so
        // it doesn't shift with every purchase.
        let spent = summary.day_to_day_today();
        let from_accounts_today: i64 = data
            .transactions
            .iter()
            .filter(|t| t.kind == TxKind::Expense && t.date == today && t.debit.is_some())
            .map(|t| t.amount)
            .sum::<i64>()
            .min(spent);
        let has_accounts = !accounts.is_empty();
        let plan_limit = summary.daily_allowance();
        let accounts_limit = if short > 0 { 0 } else { (free + from_accounts_today) / days };
        let (limit, limited_by) = if has_accounts && accounts_limit < plan_limit {
            (accounts_limit, LimitedBy::Accounts)
        } else {
            (plan_limit, LimitedBy::Plan)
        };

        let plan_tomorrow = match summary.days_left() as i64 - 1 {
            0 => MonthSummary::compute(data, month.next(), today).daily_allowance(),
            left => (summary.remaining() - summary.upcoming_total()).max(0) / left,
        };
        // On payday the accounts fill up again.
        let tomorrow = if has_accounts && days > 1 { plan_tomorrow.min(free / (days - 1)) } else { plan_tomorrow };

        let owed_later = cards.iter().map(|c| c.balance).sum::<i64>() - card_bills;
        let covered = short == 0 && free - owed_later >= ONE_PESO;
        let cards = cards
            .into_iter()
            .map(|c| CardToUse {
                id: c.card_id,
                pay_later: c.pay_later,
                verdict: if c.overdue.is_some() {
                    CardUse::Overdue
                } else if c.utilization >= 0.9 {
                    CardUse::NearLimit
                } else if !covered {
                    CardUse::NotCovered
                } else {
                    CardUse::Fine
                },
                owed: c.balance,
                bill: c.overdue.map_or(c.amount_due, |(_, unpaid)| unpaid),
                due: c.overdue.map_or(c.next_due, |(due, _)| due),
                name: c.name,
            })
            .collect();

        Self {
            has_plan: summary.spendable() > 0,
            spent,
            limit,
            left: limit - spent,
            limited_by,
            tomorrow,
            until,
            until_payday: salary.is_some(),
            payday_from: salary.map(|s| s.earliest).filter(|d| *d < until && *d > today),
            short,
            over_plan: (summary.projected_spend() - summary.spendable()).max(0),
            accounts,
            cards,
            late_loan,
        }
    }

    pub fn can_spend(&self) -> bool {
        self.has_plan && self.left >= ONE_PESO
    }

    /// The account to pay with: the one with the most to spare after bills.
    pub fn best_account(&self) -> Option<&AccountToUse> {
        self.accounts.first().filter(|a| a.free >= ONE_PESO)
    }

    /// The answer in a few words.
    pub fn headline(&self, cur: Currency) -> String {
        if self.can_spend() {
            format!("Yes, up to {}", cur.format_whole(self.left))
        } else if self.spent > 0 {
            "No, you're done for today".into()
        } else {
            "Better not today".into()
        }
    }

    /// The figures behind the answer.
    pub fn detail(&self, cur: Currency) -> String {
        let money = |c| cur.format_whole(c);
        let until = self.until.format("%b %-d");
        let mut text = match (self.can_spend(), self.spent > 0) {
            (true, true) => format!("You've spent {} of today's {} limit.", money(self.spent), money(self.limit)),
            (true, false) => "You haven't spent anything yet today.".into(),
            (false, true) if self.limit >= ONE_PESO => {
                format!("You spent {}. Today's limit was {}.", money(self.spent), money(self.limit))
            }
            (false, true) => format!("You spent {} today.", money(self.spent)),
            (false, false) => String::new(),
        };
        let mut add = |s: String| {
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(&s);
        };
        if self.limit < ONE_PESO {
            add(match self.limited_by {
                LimitedBy::Plan => "This month's plan is used up.".into(),
                LimitedBy::Accounts => format!("The money in your accounts is needed for bills due by {until}."),
            });
        } else if self.can_spend() && self.limited_by == LimitedBy::Accounts {
            add(if let Some(from) = self.payday_from {
                format!("That makes your money last until {until}. Your salary may come as early as {}.", from.format("%b %-d"))
            } else if self.until_payday {
                format!("That makes your money last until payday, {until}.")
            } else {
                format!("That makes your money last until {until}.")
            });
        }
        if !self.can_spend() && self.tomorrow >= ONE_PESO {
            add(format!("Tomorrow you can spend about {}.", money(self.tomorrow)));
        }
        text
    }

    /// Runway's own advice, for when there's none from the AI.
    pub fn advice(&self, cur: Currency) -> String {
        let money = |c| cur.format_whole(c);
        let day = |d: NaiveDate| d.format("%b %-d").to_string();
        let mut say = Vec::new();
        if let Some(c) = self.cards.iter().find(|c| c.verdict == CardUse::Overdue) {
            say.push(format!("Pay {} first: {} was due {}.", c.name, money(c.bill), day(c.due)));
        }
        if let Some(l) = &self.late_loan {
            say.push(format!("Pay {} first: {} was due {}.", l.name, money(l.amount), day(l.due)));
        }
        if self.short > 0 {
            say.push(format!(
                "Bills due by {} are {} more than your accounts hold, so buy only what you need.",
                day(self.until),
                money(self.short)
            ));
        } else if let Some(a) = self.best_account() {
            let when = if self.can_spend() { "Pay with" } else { "Next time, pay with" };
            say.push(match a.kept.iter().max_by_key(|k| k.amount) {
                Some(k) => format!("{when} {}, but keep {} there for {}, due {}.", a.name, money(k.amount), k.name, day(k.due)),
                None => format!("{when} {}.", a.name),
            });
        } else if self.accounts.is_empty() {
            say.push("Add your bank or e-wallet in Cards, and Runway can tell you which money to use.".into());
        }
        if self.over_plan >= ONE_PESO && say.len() < 2 {
            say.push(format!("This month is heading {} over your plan, so go easy on extras.", money(self.over_plan)));
        }
        if say.is_empty() {
            say.push("You're within your plan. Keep it up.".into());
        }
        say.join(" ")
    }
}

/// Takes each bill out of the accounts: from the one it's charged to, then the
/// salary account, then the fullest bank, e-wallets last. Returns the accounts,
/// most to spare first, and what they couldn't cover.
fn keep_for_bills(data: &AppData, today: NaiveDate, mut bills: Vec<BillToKeep>) -> (Vec<AccountToUse>, i64) {
    let mut sources: Vec<_> = data
        .debit_accounts
        .iter()
        .map(|a| (a.paydays.is_empty(), a.kind == AccountKind::EWallet, debit_balance_on(data, a, today), a))
        .collect();
    sources.sort_by_key(|(no_payday, wallet, balance, a)| (*no_payday, *wallet, -balance, a.id));
    let mut accounts: Vec<AccountToUse> = sources
        .into_iter()
        .map(|(_, _, balance, a)| AccountToUse { id: a.id, name: a.name.clone(), kind: a.kind, balance, free: balance.max(0), kept: Vec::new() })
        .collect();

    let mut short = 0;
    // Bills tied to an account get its money before card bills do.
    bills.sort_by_key(|b| (b.account.is_none(), b.kept.due));
    for bill in bills {
        let mut left = bill.kept.amount;
        let mut order: Vec<usize> = (0..accounts.len()).collect();
        order.sort_by_key(|i| Some(accounts[*i].id) != bill.account);
        for i in order {
            let take = left.min(accounts[i].free);
            if take > 0 {
                accounts[i].free -= take;
                accounts[i].kept.push(Kept { amount: take, ..bill.kept.clone() });
                left -= take;
            }
        }
        short += left;
    }
    accounts.sort_by_key(|a| -a.free);
    if accounts.is_empty() { (accounts, 0) } else { (accounts, short) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::debit::DebitInput;
    use crate::model::{CardInput, TxInput};
    use crate::money::PESO;
    use crate::subscriptions::SubscriptionInput;

    fn d(m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, m, day).unwrap()
    }

    /// Salary 31,000 (1,000 a day in December, no savings goal), nothing owned.
    fn base() -> AppData {
        let mut data = AppData::default();
        data.settings.salary = 3_100_000;
        data.settings.savings_goal_pct = 0;
        data
    }

    fn account(data: &mut AppData, name: &str, balance: i64, paydays: Vec<u8>, kind: AccountKind) -> u64 {
        data.add_debit(DebitInput { name: name.into(), paydays, kind }, balance, d(12, 1)).unwrap()
    }

    fn card(data: &mut AppData, name: &str, due_day: u8, owed: i64) -> u64 {
        data.add_card(CardInput {
            name: name.into(),
            limit: 10_000_000,
            due_day,
            statement_day: Some(1),
            apr_bps: 0,
            opening_balance: owed,
            opening_date: d(12, 1),
            opening_billed: None,
        })
        .unwrap()
    }

    fn spend(data: &mut AppData, amount: i64, date: NaiveDate, card: Option<u64>, debit: Option<u64>) {
        data.add_transaction(TxInput {
            kind: TxKind::Expense,
            amount,
            category_id: 2,
            date,
            note: String::new(),
            account: card,
            goal: None,
            debit,
            recipient: None,
        })
        .unwrap();
    }

    #[test]
    fn plan_sets_the_limit_when_accounts_hold_plenty() {
        let mut data = base();
        let bpi = account(&mut data, "BPI", 9_000_000, vec![30], AccountKind::Bank);
        spend(&mut data, 20_000, d(12, 10), None, Some(bpi));
        let t = SpendToday::compute(&data, d(12, 10));
        assert_eq!((t.limit, t.spent, t.limited_by), (3_100_000 / 22, 20_000, LimitedBy::Plan));
        assert_eq!((t.until, t.until_payday), (d(12, 30), true));
        assert!(t.can_spend());
        assert_eq!(t.headline(PESO), "Yes, up to ₱1,209");
        assert_eq!(t.detail(PESO), "You've spent ₱200 of today's ₱1,409 limit.");
        assert_eq!(t.advice(PESO), "Pay with BPI.");
    }

    #[test]
    fn accounts_have_to_last_until_payday() {
        let mut data = base();
        let bpi = account(&mut data, "BPI", 1_000_000, vec![20], AccountKind::Bank);
        card(&mut data, "Visa", 15, 600_000);
        // 10,000 - 6,000 for Visa = 4,000 over the 10 days to payday.
        let t = SpendToday::compute(&data, d(12, 10));
        assert_eq!((t.limit, t.limited_by), (40_000, LimitedBy::Accounts));
        assert_eq!(t.accounts[0].free, 400_000);
        assert_eq!(t.accounts[0].kept, vec![Kept { name: "Visa".into(), amount: 600_000, due: d(12, 15) }]);
        assert!(t.detail(PESO).ends_with("That makes your money last until payday, Dec 20."));
        assert_eq!(t.advice(PESO), "Pay with BPI, but keep ₱6,000 there for Visa, due Dec 15.");
        // Buying something doesn't move the day's limit, only what's left.
        spend(&mut data, 50_000, d(12, 10), None, Some(bpi));
        let t = SpendToday::compute(&data, d(12, 10));
        assert_eq!((t.limit, t.left), (40_000, -10_000));
        assert_eq!(t.headline(PESO), "No, you're done for today");
        assert_eq!(t.detail(PESO), "You spent ₱500. Today's limit was ₱400. Tomorrow you can spend about ₱389.");
    }

    #[test]
    fn a_bill_after_payday_is_not_kept_aside() {
        let mut data = base();
        account(&mut data, "BPI", 1_000_000, vec![12], AccountKind::Bank);
        card(&mut data, "Visa", 15, 600_000);
        let t = SpendToday::compute(&data, d(12, 10));
        assert_eq!(t.accounts[0].free, 1_000_000);
        // Still enough for the card, so it may be used.
        assert_eq!(t.cards[0].verdict, CardUse::Fine);
    }

    #[test]
    fn bills_bigger_than_the_accounts_stop_spending() {
        let mut data = base();
        account(&mut data, "BPI", 200_000, vec![20], AccountKind::Bank);
        account(&mut data, "GCash", 100_000, vec![], AccountKind::EWallet);
        card(&mut data, "Visa", 15, 600_000);
        let t = SpendToday::compute(&data, d(12, 10));
        assert_eq!((t.limit, t.short), (0, 300_000));
        assert!(!t.can_spend() && t.best_account().is_none());
        assert_eq!(t.cards[0].verdict, CardUse::NotCovered);
        assert_eq!(t.headline(PESO), "Better not today");
        assert_eq!(t.detail(PESO), "The money in your accounts is needed for bills due by Dec 20.");
        assert!(t.advice(PESO).starts_with("Bills due by Dec 20 are ₱3,000 more than your accounts hold"));
    }

    #[test]
    fn overdue_card_comes_first_and_is_not_used() {
        let mut data = base();
        account(&mut data, "BPI", 5_000_000, vec![30], AccountKind::Bank);
        card(&mut data, "Visa", 5, 600_000);
        let t = SpendToday::compute(&data, d(12, 10));
        assert_eq!(t.cards[0].verdict, CardUse::Overdue);
        assert_eq!(t.accounts[0].free, 4_400_000);
        assert!(t.advice(PESO).starts_with("Pay Visa first: ₱6,000 was due Dec 5."));
    }

    #[test]
    fn subscriptions_come_out_of_their_own_account() {
        let mut data = base();
        account(&mut data, "BPI", 1_000_000, vec![30], AccountKind::Bank);
        let gcash = account(&mut data, "GCash", 100_000, vec![], AccountKind::EWallet);
        data.add_subscription(SubscriptionInput {
            name: "Netflix".into(),
            amount: 55_000,
            billing_day: 20,
            category_id: 2,
            account: None,
            debit: Some(gcash),
            start: d(12, 1),
        })
        .unwrap();
        let t = SpendToday::compute(&data, d(12, 10));
        let g = t.accounts.iter().find(|a| a.id == gcash).unwrap();
        assert_eq!((g.free, g.kept[0].name.as_str()), (45_000, "Netflix"));
        assert_eq!(t.best_account().unwrap().name, "BPI");
    }

    #[test]
    fn works_without_accounts_payday_or_income() {
        let t = SpendToday::compute(&base(), d(12, 31));
        assert_eq!((t.limited_by, t.until_payday, t.short), (LimitedBy::Plan, false, 0));
        // The last day of the month: tomorrow is January's plan.
        assert_eq!(t.tomorrow, 100_000);
        assert!(t.advice(PESO).starts_with("Add your bank"));
        let t = SpendToday::compute(&AppData::default(), d(12, 10));
        assert!(!t.has_plan && !t.can_spend());
    }

    #[test]
    fn rent_today_is_not_todays_spending() {
        let mut data = base();
        let bpi = account(&mut data, "BPI", 5_000_000, vec![30], AccountKind::Bank);
        spend(&mut data, 1_000_000, d(12, 10), None, Some(bpi));
        let t = SpendToday::compute(&data, d(12, 10));
        assert_eq!((t.spent, t.limit), (0, 2_100_000 / 22));
        assert!(t.can_spend());
    }

    #[test]
    fn says_when_the_month_is_heading_over() {
        let mut data = base();
        account(&mut data, "BPI", 9_000_000, vec![30], AccountKind::Bank);
        for day in 1..=10 {
            spend(&mut data, 120_000, d(12, day), None, None);
        }
        let t = SpendToday::compute(&data, d(12, 11));
        assert!(t.over_plan > 0);
        assert!(t.advice(PESO).contains("over your plan"));
    }
}
