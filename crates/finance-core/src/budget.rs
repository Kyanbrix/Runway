//! The user's own plan for a month's income: what their category limits set
//! aside for needs and wants, what their savings goal keeps, and what is still
//! left to assign. No fixed ratio is imposed; every share comes from their
//! own numbers.

use crate::analysis::MonthSummary;
use crate::model::CategoryKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IncomePlan {
    /// Total income for the month: salary plus income recorded that month.
    pub income: i64,
    /// Sum of the monthly limits on need categories.
    pub needs: i64,
    /// Sum of the monthly limits on want categories.
    pub wants: i64,
    /// What the savings goal keeps from `income`.
    pub savings: i64,
}

impl IncomePlan {
    pub fn new(income: i64, needs: i64, wants: i64, savings_goal_pct: u8) -> Self {
        let income = income.max(0);
        Self {
            income,
            needs: needs.max(0),
            wants: wants.max(0),
            savings: income * savings_goal_pct.min(100) as i64 / 100,
        }
    }

    /// The plan for the month in `summary`, from its category limits.
    pub fn of(summary: &MonthSummary) -> Self {
        let limits = |kind: CategoryKind| -> i64 {
            summary
                .by_category
                .iter()
                .filter(|c| c.kind == kind)
                .map(|c| c.budget)
                .sum()
        };
        Self::new(
            summary.income(),
            limits(CategoryKind::Need),
            limits(CategoryKind::Want),
            summary.savings_goal_pct,
        )
    }

    /// Whether any category has a limit yet.
    pub fn has_limits(&self) -> bool {
        self.needs + self.wants > 0
    }

    /// Needs, wants and savings together.
    pub fn planned(&self) -> i64 {
        self.needs + self.wants + self.savings
    }

    /// Income not yet given to a limit or the savings goal. Negative when the
    /// plan promises more than the month brings in.
    pub fn unassigned(&self) -> i64 {
        self.income - self.planned()
    }

    pub fn over_planned(&self) -> bool {
        self.unassigned() < 0
    }

    /// Whole-number percentages of income for needs, wants, savings and the
    /// unassigned rest, in that order. When the plan fits inside income they
    /// add up to exactly 100 (largest remainder); when it doesn't, each is
    /// rounded on its own and the unassigned share is 0.
    pub fn shares(&self) -> [u32; 4] {
        if self.income <= 0 {
            return [0; 4];
        }
        let parts = [self.needs, self.wants, self.savings, self.unassigned().max(0)];
        let exact: Vec<f64> = parts
            .iter()
            .map(|p| *p as f64 * 100.0 / self.income as f64)
            .collect();
        if self.over_planned() {
            return [
                exact[0].round() as u32,
                exact[1].round() as u32,
                exact[2].round() as u32,
                0,
            ];
        }
        let mut out = [0u32; 4];
        for (o, e) in out.iter_mut().zip(&exact) {
            *o = e.floor() as u32;
        }
        let mut short = 100u32.saturating_sub(out.iter().sum());
        let mut order: Vec<usize> = (0..4).collect();
        order.sort_by(|a, b| {
            let ra = exact[*a] - exact[*a].floor();
            let rb = exact[*b] - exact[*b].floor();
            rb.total_cmp(&ra)
        });
        for i in order {
            if short == 0 {
                break;
            }
            if exact[i] > exact[i].floor() {
                out[i] += 1;
                short -= 1;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AppData, TxInput, TxKind};
    use crate::month::YearMonth;
    use chrono::NaiveDate;

    #[test]
    fn no_limits_leaves_everything_but_savings_unassigned() {
        let plan = IncomePlan::new(3_000_000, 0, 0, 20);
        assert!(!plan.has_limits());
        assert_eq!(plan.savings, 600_000);
        assert_eq!(plan.unassigned(), 2_400_000);
        assert_eq!(plan.shares(), [0, 0, 20, 80]);
    }

    #[test]
    fn limits_under_income() {
        let plan = IncomePlan::new(4_500_000, 1_900_000, 1_400_000, 20);
        assert!(plan.has_limits());
        assert!(!plan.over_planned());
        assert_eq!(plan.planned(), 4_200_000);
        assert_eq!(plan.unassigned(), 300_000);
        let shares = plan.shares();
        assert_eq!(shares.iter().sum::<u32>(), 100);
        assert_eq!(shares, [42, 31, 20, 7]);
    }

    #[test]
    fn shares_always_add_to_100_when_the_plan_fits() {
        // Thirds don't divide evenly; the remainder goes to the largest fractions.
        let plan = IncomePlan::new(300_000, 100_000, 100_000, 0);
        assert_eq!(plan.shares().iter().sum::<u32>(), 100);
        let plan = IncomePlan::new(1_000_000, 333_300, 333_300, 33);
        assert_eq!(plan.shares().iter().sum::<u32>(), 100);
    }

    #[test]
    fn over_planned() {
        let plan = IncomePlan::new(3_000_000, 2_000_000, 1_000_000, 20);
        assert!(plan.over_planned());
        assert_eq!(plan.unassigned(), -600_000);
        assert_eq!(plan.shares(), [67, 33, 20, 0]);
    }

    #[test]
    fn zero_income() {
        let plan = IncomePlan::new(0, 500_000, 200_000, 20);
        assert_eq!(plan.savings, 0);
        assert_eq!(plan.shares(), [0; 4]);
        assert!(plan.over_planned());
    }

    #[test]
    fn high_savings_goal() {
        let plan = IncomePlan::new(2_000_000, 600_000, 200_000, 60);
        assert_eq!(plan.savings, 1_200_000);
        assert_eq!(plan.unassigned(), 0);
        assert_eq!(plan.shares(), [30, 10, 60, 0]);
        let plan = IncomePlan::new(2_000_000, 600_000, 200_000, 90);
        assert!(plan.over_planned());
    }

    #[test]
    fn plan_from_a_month_counts_extra_income_and_limits_by_kind() {
        let mut data = AppData::default();
        data.settings.salary = 3_000_000;
        data.settings.savings_goal_pct = 10;
        for c in data.categories.iter_mut() {
            c.budget = match c.kind {
                CategoryKind::Need => 100_000,
                CategoryKind::Want => 50_000,
            };
        }
        let needs = data.categories.iter().filter(|c| c.kind == CategoryKind::Need).count() as i64;
        let wants = data.categories.len() as i64 - needs;
        data.add_transaction(TxInput {
            kind: TxKind::Income,
            amount: 1_000_000,
            category_id: crate::model::OTHER_CATEGORY_ID,
            date: NaiveDate::from_ymd_opt(2026, 12, 5).unwrap(),
            note: String::new(),
            account: None,
            goal: None,
            debit: None,
            recipient: None,
        })
        .unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 12, 10).unwrap();
        let s = MonthSummary::compute(&data, YearMonth::of(today), today);
        let plan = IncomePlan::of(&s);
        assert_eq!(plan.income, 4_000_000);
        assert_eq!(plan.needs, needs * 100_000);
        assert_eq!(plan.wants, wants * 50_000);
        assert_eq!(plan.savings, 400_000);
    }
}
