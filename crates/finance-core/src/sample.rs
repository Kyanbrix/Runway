//! Realistic demo data so the app can be explored before real entries exist.

use chrono::{Datelike, NaiveDate};

use crate::accounts::amount_due;
use crate::model::{AppData, CardInput, GoalInput, TxInput, TxKind};
use crate::debit::DebitInput;
use crate::installments::InstallmentInput;
use crate::subscriptions::SubscriptionInput;
use crate::month::YearMonth;

/// Small deterministic PRNG so the sample looks the same every time.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }

    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() as i64 % (hi - lo + 1))
    }

    fn chance(&mut self, pct: u64) -> bool {
        self.next() % 100 < pct
    }
}

/// Fills three months of history plus the current month up to `today`, for a
/// salary of 45,000 units: two credit cards (paid in full each due date), an
/// emergency-fund savings account, a debit account that receives the salary,
/// two goals and five subscriptions. Wants run a little hot in the
/// current month so the insights have something to say.
pub fn sample_data(today: NaiveDate) -> AppData {
    let mut data = AppData::default();
    data.settings.salary = 4_500_000;
    data.settings.savings_goal_pct = 20;
    data.settings.onboarded = true;

    let mut rng = Lcg(0x5eed_cafe);
    let now = YearMonth::of(today);
    let months = now.trailing(4);
    let start = months[0].first_day();
    let budgets: [(u64, i64); 9] = [
        (1, 1_200_000),
        (2, 600_000),
        (3, 150_000),
        (4, 480_000),
        (5, 400_000),
        (6, 350_000),
        (7, 250_000),
        (8, 80_000),
        (9, 60_000),
    ];
    for (id, b) in budgets {
        if let Some(c) = data.categories.iter_mut().find(|c| c.id == id) {
            c.budget = b;
        }
    }

    let card = |name: &str, limit, due_day, statement_day, apr_bps| CardInput {
        name: name.into(),
        limit,
        due_day,
        statement_day: Some(statement_day),
        apr_bps,
        opening_balance: 0,
        opening_date: start,
        opening_billed: None,
    };
    let visa = data.add_card(card("Visa Platinum", 8_000_000, 15, 25, 2400)).expect("sample card");
    let master = data.add_card(card("Mastercard", 3_000_000, 22, 1, 3000)).expect("sample card");
    let fund = data.add_savings("Savings account", 3_500_000).expect("sample savings");
    // Salary lands here semi-monthly; rent, bills and card payments go out of it.
    let bpi = data
        .add_debit(DebitInput { name: "BPI Debit".into(), paydays: vec![15, 30], kind: crate::debit::AccountKind::Bank }, 800_000, start.pred_opt().expect("valid date"))
        .expect("sample debit");
    let emergency = data
        .add_goal(
            GoalInput {
                name: "Emergency fund".into(),
                target: 9_000_000,
                deadline: Some(YearMonth::new(today.year() + 1, today.month()).day(1)),
                starting_amount: 3_000_000,
            },
            start,
        )
        .expect("sample goal");
    let laptop = data
        .add_goal(
            GoalInput {
                name: "New laptop".into(),
                target: 4_500_000,
                deadline: Some(YearMonth::of(today).next().next().next().next().next().next().day(1)),
                starting_amount: 1_000_000,
            },
            start,
        )
        .expect("sample goal");

    for &month in &months {
        let last_day = if month == now { today.day() } else { month.days() };
        let mut add = |day: u32, amount: i64, cat: u64, note: &str, account: Option<u64>| {
            if day <= last_day {
                let _ = data.add_transaction(TxInput {
                    kind: TxKind::Expense,
                    amount,
                    category_id: cat,
                    date: month.day(day),
                    note: note.to_string(),
                    account: account.filter(|a| *a != bpi),
                    goal: None,
                    debit: account.filter(|a| *a == bpi),
                    recipient: None,
                });
            }
        };
        add(1, 1_200_000, 1, "Rent", Some(bpi));
        add(5, rng.range(180_000, 260_000), 4, "Electricity & water", Some(bpi));
        // Wants run hotter in the current month so the insights have something to say.
        let hot = if month == now { 2 } else { 1 };
        for day in 1..=last_day {
            let weekday = month.day(day).weekday().number_from_monday();
            let weekend = weekday >= 6;
            if day % 5 == 2 {
                add(day, rng.range(70_000, 130_000), 2, "Groceries", Some(visa));
            }
            if !weekend && rng.chance(80) {
                add(day, rng.range(4_000, 9_000), 3, "Commute", None);
            }
            if rng.chance(if weekend { 60 } else { 25 }) {
                let card = if rng.chance(50) { Some(master) } else { None };
                add(day, rng.range(15_000, if weekend { 60_000 } else { 35_000 }), 5, "Lunch / dinner out", card);
            }
            if rng.chance(40) {
                add(day, rng.range(9_000, 18_000), 5, "Coffee & snacks", Some(bpi));
            }
            if rng.chance(if weekend { 18 * hot } else { 5 * hot }) {
                add(day, rng.range(30_000, 180_000), 6, "Online order", Some(master));
            }
            if weekend && rng.chance(35) {
                add(day, rng.range(25_000, 90_000), 7, "Movies / games / outings", Some(visa));
            }
            if rng.chance(3) {
                add(day, rng.range(20_000, 80_000), 8, "Pharmacy", Some(bpi));
            }
            if rng.chance(4) {
                add(day, rng.range(10_000, 50_000), 9, "Misc", None);
            }
        }
        // Pay yourself first: savings move out right after payday.
        for (amount, goal) in [(600_000, emergency), (250_000, laptop)] {
            if month.day(2) <= today {
                let _ = data.add_transaction(TxInput {
                    kind: TxKind::SavingsDeposit,
                    amount,
                    category_id: 0,
                    date: month.day(2),
                    note: String::new(),
                    account: Some(fund),
                    goal: Some(goal),
                    debit: Some(bpi),
                    recipient: None,
                });
            }
        }
        if month != now || today.day() >= 20 {
            let _ = data.add_transaction(TxInput {
                kind: TxKind::Income,
                amount: rng.range(150_000, 400_000),
                category_id: 0,
                date: month.day(20),
                note: "Side gig".to_string(),
                account: None,
                goal: None,
                debit: Some(bpi),
                recipient: None,
            });
        }
    }

    // Fixed monthly charges, recorded automatically on their billing day.
    for (name, amount, day, cat, card) in [
        ("Internet", 129_900, 8, 4, Some(visa)),
        ("Phone plan", 59_900, 12, 4, Some(visa)),
        ("Netflix", 54_900, 15, 7, Some(master)),
        ("Spotify", 19_400, 22, 7, Some(master)),
        ("YouTube Premium", 15_900, 27, 7, None),
    ] {
        let _ = data.add_subscription(SubscriptionInput {
            name: name.into(),
            amount,
            billing_day: day,
            category_id: cat,
            account: card,
            start,
            debit: if card.is_none() { Some(bpi) } else { None },
        });
    }
    data.sync_subscriptions(today);

    // A phone on a 12-month 0% plan.
    let _ = data.add_installment(
        InstallmentInput {
            card: visa,
            name: "Phone".into(),
            category_id: 6,
            price: 3_599_000,
            months: 12,
            addon_bps: 0,
            bought: today - chrono::Duration::days(75),
            already_billed: 0,
        },
        today,
    );
    data.sync_installments(today);

    // Pay every statement in full on its due date, oldest first.
    let mut dues: Vec<(NaiveDate, u64)> = months
        .iter()
        .flat_map(|m| data.cards.iter().map(move |c| (m.day(c.due_day as u32), c.id)))
        .filter(|(due, _)| *due < today)
        .collect();
    dues.sort();
    for (due, card_id) in dues {
        let card = data.card(card_id).expect("sample card").clone();
        let owed = amount_due(&data, &card, due);
        if owed > 0 {
            let _ = data.add_transaction(TxInput {
                kind: TxKind::CardPayment,
                amount: owed,
                category_id: 0,
                date: due,
                note: String::new(),
                account: Some(card_id),
                goal: None,
                debit: Some(bpi),
                recipient: None,
            });
        }
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_is_deterministic_and_bounded() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
        let a = sample_data(today);
        let b = sample_data(today);
        assert_eq!(a, b);
        assert!(a.transactions.iter().all(|t| t.date <= today));
        assert!(a.transactions.len() > 100);
    }
}
