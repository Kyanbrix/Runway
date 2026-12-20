//! Savings goals: how far along each one is and what it needs per month.

use chrono::NaiveDate;

use crate::model::{AppData, Goal, TxKind};
use crate::month::YearMonth;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GoalState {
    Reached,
    /// Saved at least what an even pace to the deadline expects by now.
    OnTrack,
    /// Behind an even pace to the deadline.
    Behind,
    /// The deadline passed before the target was reached.
    Missed,
    /// No deadline set, so no schedule to judge against.
    Open,
}

impl GoalState {
    pub fn label(self) -> &'static str {
        match self {
            GoalState::Reached => "Reached",
            GoalState::OnTrack => "On track",
            GoalState::Behind => "Behind",
            GoalState::Missed => "Date passed",
            GoalState::Open => "No date",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct GoalStatus {
    pub goal_id: u64,
    pub name: String,
    pub target: i64,
    pub saved: i64,
    pub remaining: i64,
    pub progress: f64,
    pub deadline: Option<NaiveDate>,
    /// Saving months left before the deadline (at least 1 while it's in the future).
    pub months_left: Option<u32>,
    /// What to put aside each month to make the deadline.
    pub monthly_needed: Option<i64>,
    /// Tagged deposits minus withdrawals in the month being viewed.
    pub this_month: i64,
    pub state: GoalState,
}

pub fn goal_status(data: &AppData, goal: &Goal, today: NaiveDate, month: YearMonth) -> GoalStatus {
    let (mut saved, mut this_month) = (goal.starting_amount, 0);
    for t in data.transactions.iter().filter(|t| t.goal == Some(goal.id)) {
        let signed = match t.kind {
            TxKind::SavingsDeposit => t.amount,
            TxKind::SavingsWithdrawal => -t.amount,
            _ => 0,
        };
        saved += signed;
        if month.contains(t.date) {
            this_month += signed;
        }
    }
    let remaining = (goal.target - saved).max(0);
    let progress = if goal.target > 0 { saved.max(0) as f64 / goal.target as f64 } else { 0.0 };

    let (months_left, monthly_needed) = match goal.deadline {
        Some(deadline) if deadline > today => {
            let days = (deadline - today).num_days() as f64;
            let months = ((days / 30.44).ceil() as u32).max(1);
            (Some(months), Some((remaining + months as i64 - 1) / months as i64))
        }
        _ => (None, None),
    };

    let state = if saved >= goal.target {
        GoalState::Reached
    } else {
        match goal.deadline {
            None => GoalState::Open,
            Some(deadline) if deadline <= today => GoalState::Missed,
            Some(deadline) => {
                let total = (deadline - goal.created).num_days().max(1) as f64;
                let elapsed = (today - goal.created).num_days().clamp(0, total as i64) as f64;
                let expected = goal.starting_amount as f64
                    + (goal.target - goal.starting_amount) as f64 * elapsed / total;
                // A month of grace before calling a fresh goal "behind".
                if elapsed >= 30.0 && (saved as f64) < expected * 0.95 {
                    GoalState::Behind
                } else {
                    GoalState::OnTrack
                }
            }
        }
    };

    GoalStatus {
        goal_id: goal.id,
        name: goal.name.clone(),
        target: goal.target,
        saved,
        remaining,
        progress,
        deadline: goal.deadline,
        months_left,
        monthly_needed,
        this_month,
        state,
    }
}

pub fn goal_statuses(data: &AppData, today: NaiveDate, month: YearMonth) -> Vec<GoalStatus> {
    data.goals.iter().map(|g| goal_status(data, g, today, month)).collect()
}

/// Total monthly saving all unfinished, dated goals need.
pub fn monthly_need(statuses: &[GoalStatus]) -> i64 {
    statuses
        .iter()
        .filter(|g| g.state != GoalState::Reached)
        .filter_map(|g| g.monthly_needed)
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{GoalInput, TxInput};

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn setup(deadline: Option<NaiveDate>) -> (AppData, u64, u64) {
        let mut data = AppData::default();
        let acct = data.add_savings("Savings", 0).unwrap();
        let goal = data
            .add_goal(
                GoalInput { name: "Laptop".into(), target: 6_000_000, deadline, starting_amount: 1_000_000 },
                d(2026, 6, 1),
            )
            .unwrap();
        (data, acct, goal)
    }

    fn deposit(data: &mut AppData, acct: u64, goal: u64, date: NaiveDate, amount: i64) {
        data.add_transaction(TxInput {
            kind: TxKind::SavingsDeposit,
            amount,
            category_id: 0,
            date,
            note: String::new(),
            account: Some(acct),
            goal: Some(goal),
            debit: None,
            recipient: None,
        })
        .unwrap();
    }

    #[test]
    fn monthly_need_spreads_the_rest() {
        let (data, _, id) = setup(Some(d(2027, 6, 1)));
        let s = goal_status(&data, data.goal(id).unwrap(), d(2026, 12, 1), YearMonth::new(2026, 12));
        assert_eq!(s.saved, 1_000_000);
        assert_eq!(s.remaining, 5_000_000);
        assert_eq!(s.months_left, Some(6));
        assert_eq!(s.monthly_needed, Some(5_000_000 / 6 + 1));
    }

    #[test]
    fn behind_and_on_track() {
        let (mut data, acct, id) = setup(Some(d(2027, 6, 1)));
        // Half the time gone: an even pace expects 1,000,000 + 2,500,000.
        let today = d(2026, 12, 1);
        let behind = goal_status(&data, data.goal(id).unwrap(), today, YearMonth::of(today));
        assert_eq!(behind.state, GoalState::Behind);
        deposit(&mut data, acct, id, d(2026, 11, 1), 2_500_000);
        let on = goal_status(&data, data.goal(id).unwrap(), today, YearMonth::of(today));
        assert_eq!(on.state, GoalState::OnTrack);
        assert_eq!(on.this_month, 0);
    }

    #[test]
    fn reached_missed_and_open() {
        let (mut data, acct, id) = setup(Some(d(2026, 10, 1)));
        let late = goal_status(&data, data.goal(id).unwrap(), d(2026, 12, 1), YearMonth::new(2026, 12));
        assert_eq!(late.state, GoalState::Missed);
        assert_eq!(late.monthly_needed, None);
        deposit(&mut data, acct, id, d(2026, 12, 1), 5_000_000);
        let done = goal_status(&data, data.goal(id).unwrap(), d(2026, 12, 2), YearMonth::new(2026, 12));
        assert_eq!(done.state, GoalState::Reached);
        assert_eq!(done.this_month, 5_000_000);

        let (data, _, open) = setup(None);
        let s = goal_status(&data, data.goal(open).unwrap(), d(2026, 12, 1), YearMonth::new(2026, 12));
        assert_eq!(s.state, GoalState::Open);
        assert_eq!(monthly_need(&[s]), 0);
    }
}
