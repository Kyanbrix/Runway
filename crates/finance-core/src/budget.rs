//! Budget suggestions built on the 50/30/20 guideline: half of take-home pay for
//! needs, the savings goal set aside first, and the rest for wants.

use crate::model::{AppData, CategoryKind, TxKind};
use crate::month::YearMonth;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Split {
    pub needs: i64,
    pub wants: i64,
    pub savings: i64,
}

/// Needs get 50%; savings get the user's goal; wants get what's left (never below zero,
/// with needs trimmed if a very high goal leaves no room).
pub fn split_income(income: i64, savings_goal_pct: u8) -> Split {
    let goal = savings_goal_pct.min(90) as i64;
    let needs_pct = 50.min(100 - goal);
    let wants_pct = 100 - goal - needs_pct;
    Split {
        needs: income * needs_pct / 100,
        wants: income * wants_pct / 100,
        savings: income * goal / 100,
    }
}

/// Starting weights for the default categories, used when there's no history yet.
fn default_weight(name: &str) -> i64 {
    match name.to_ascii_lowercase().as_str() {
        "housing" => 50,
        "groceries" => 22,
        "transport" => 12,
        "bills & utilities" => 10,
        "health" => 6,
        "eating out" => 35,
        "shopping" => 30,
        "fun & hobbies" => 25,
        "other" => 10,
        _ => 10,
    }
}

/// Suggests a monthly limit for every category.
///
/// Within each group (needs / wants) the group's share of income is divided in
/// proportion to what was actually spent over the last three full months, blended
/// 50/50 with sensible defaults so a quiet month doesn't zero a category out.
/// Results are rounded down to whole units.
pub fn suggest_budgets(data: &AppData, current: YearMonth) -> Vec<(u64, i64)> {
    let split = split_income(data.settings.salary, data.settings.savings_goal_pct);
    let history: Vec<YearMonth> = current.prev().trailing(3);

    let spent_in = |cat: u64| -> i64 {
        data.transactions
            .iter()
            .filter(|t| {
                t.kind == TxKind::Expense
                    && t.category_id == cat
                    && history.iter().any(|m| m.contains(t.date))
            })
            .map(|t| t.amount)
            .sum()
    };

    let mut out = Vec::with_capacity(data.categories.len());
    for kind in [CategoryKind::Need, CategoryKind::Want] {
        let pool = if kind == CategoryKind::Need {
            split.needs
        } else {
            split.wants
        };
        let cats: Vec<_> = data.categories.iter().filter(|c| c.kind == kind).collect();
        if cats.is_empty() {
            continue;
        }
        let defaults: Vec<i64> = cats.iter().map(|c| default_weight(&c.name)).collect();
        let default_total: i64 = defaults.iter().sum::<i64>().max(1);
        let spent: Vec<i64> = cats.iter().map(|c| spent_in(c.id)).collect();
        let spent_total: i64 = spent.iter().sum();

        for (i, c) in cats.iter().enumerate() {
            let default_share = defaults[i] as f64 / default_total as f64;
            let share = if spent_total > 0 {
                0.5 * default_share + 0.5 * (spent[i] as f64 / spent_total as f64)
            } else {
                default_share
            };
            let amount = (pool as f64 * share) as i64;
            out.push((c.id, amount / 100 * 100));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classic_split() {
        assert_eq!(
            split_income(1_000_000, 20),
            Split {
                needs: 500_000,
                wants: 300_000,
                savings: 200_000
            }
        );
        assert_eq!(
            split_income(1_000_000, 60),
            Split {
                needs: 400_000,
                wants: 0,
                savings: 600_000
            }
        );
        assert_eq!(
            split_income(1_000_000, 0),
            Split {
                needs: 500_000,
                wants: 500_000,
                savings: 0
            }
        );
    }

    #[test]
    fn suggestions_fit_inside_the_split() {
        let mut data = AppData::default();
        data.settings.salary = 3_000_000;
        let suggestions = suggest_budgets(&data, YearMonth::new(2026, 12));
        assert_eq!(suggestions.len(), data.categories.len());
        let split = split_income(3_000_000, 20);
        let needs: i64 = suggestions
            .iter()
            .filter(|(id, _)| data.category(*id).unwrap().kind == CategoryKind::Need)
            .map(|(_, a)| a)
            .sum();
        assert!(needs <= split.needs && needs > split.needs * 98 / 100);
        let total: i64 = suggestions.iter().map(|(_, a)| a).sum();
        assert!(total <= split.needs + split.wants);
        assert!(suggestions.iter().all(|(_, a)| a % 100 == 0));
    }

    #[test]
    fn history_shifts_shares() {
        use crate::model::TxInput;
        use chrono::NaiveDate;
        let mut data = AppData::default();
        data.settings.salary = 3_000_000;
        let base = suggest_budgets(&data, YearMonth::new(2026, 12));
        // Lots of shopping last month, nothing else in wants.
        data.add_transaction(TxInput {
            kind: TxKind::Expense,
            amount: 50_000,
            category_id: 6,
            date: NaiveDate::from_ymd_opt(2026, 11, 10).unwrap(),
            note: String::new(),
        account: None,
        goal: None,
        debit: None,
        })
        .unwrap();
        let shifted = suggest_budgets(&data, YearMonth::new(2026, 12));
        let get = |v: &[(u64, i64)], id| v.iter().find(|(c, _)| *c == id).unwrap().1;
        assert!(get(&shifted, 6) > get(&base, 6));
        assert!(get(&shifted, 5) < get(&base, 5));
    }
}
