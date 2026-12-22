//! Plain-language suggestions generated from a month's numbers. Each rule looks
//! for one habit that leads to overspending and says what to do about it.

use chrono::NaiveDate;

use crate::accounts::{HEALTHY_UTILIZATION, card_statuses};
use crate::debit::{debit_balance_expected, debit_balance_on};
use crate::analysis::{MonthSummary, MonthTiming, Pace};
use crate::goals::{GoalState, goal_statuses, monthly_need};
use crate::budget::IncomePlan;
use crate::model::{AppData, TxKind};
use crate::money::PESO;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    Critical,
    Warning,
    Tip,
    Good,
}

impl Severity {
    pub fn label(self) -> &'static str {
        match self {
            Severity::Critical => "Act now",
            Severity::Warning => "Watch this",
            Severity::Tip => "Tip",
            Severity::Good => "On track",
        }
    }
}

/// Something the UI can offer as a button next to an insight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InsightAction {
    OpenSettings,
    AddExpense,
    ShowCategory(u64),
    /// Open the payment form for this card.
    RecordPayment(u64),
    OpenAccounts,
    OpenGoals,
    OpenSubscriptions,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Insight {
    pub severity: Severity,
    pub title: String,
    pub detail: String,
    pub action: Option<InsightAction>,
}

impl Insight {
    fn new(severity: Severity, title: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            severity,
            title: title.into(),
            detail: detail.into(),
            action: None,
        }
    }

    fn with(mut self, action: InsightAction) -> Self {
        self.action = Some(action);
        self
    }
}

fn pct(v: f64) -> String {
    format!("{:.0}%", v * 100.0)
}

/// Builds suggestions for the month in `summary`, most urgent first.
pub fn generate(
    data: &AppData,
    summary: &MonthSummary,
    previous: Option<&MonthSummary>,
) -> Vec<Insight> {
    let cur = PESO;
    let money = move |c: i64| cur.format_whole(c);
    let mut out = Vec::new();
    let income = summary.income();
    let is_current = matches!(summary.timing, MonthTiming::Current { .. });

    if data.settings.salary <= 0 {
        out.push(
            Insight::new(
                Severity::Warning,
                "Add your monthly take-home pay",
                "Your plan, daily allowance and every suggestion here are worked out from your salary.",
            )
            .with(InsightAction::OpenSettings),
        );
    }

    // Credit cards (due dates, missed payments, utilization, whether this month's
    // pay can clear them) and goals. These matter even before anything is spent.
    let account_insights = match summary.timing {
        MonthTiming::Current { today } => {
            let today = summary.month.day(today);
            let mut v = card_insights(data, summary, today, &money);
            v.extend(loan_insights(data, today, &money));
            v.extend(goal_insights(data, summary, today, &money));
            v
        }
        _ => Vec::new(),
    };

    if summary.expense_count == 0 {
        out.extend(account_insights);
        if is_current {
            out.push(
                Insight::new(
                    Severity::Tip,
                    "Log what you spend as you go",
                    "Recording each purchase the moment it happens takes seconds and is the habit that makes the month visible. Start with today's.",
                )
                .with(InsightAction::AddExpense),
            );
        }
        out.sort_by_key(|i| i.severity);
        return out;
    }

    // 1. Spending more than earning: the direct road to debt.
    if income > 0 && summary.spent > income {
        out.push(Insight::new(
            Severity::Critical,
            format!("You've spent {} more than you earned", money(summary.spent - income)),
            "Anything beyond your income is paid with savings or credit. Pause every want purchase until next payday and cover only essentials.",
        ));
    } else if income > 0 && summary.pace() == Pace::Overspent {
        out.push(Insight::new(
            Severity::Critical,
            "Your spending plan for the month is used up",
            format!(
                "You've spent {} of a {} plan. What you spend from now on comes out of the {} you meant to save.",
                money(summary.spent),
                money(summary.spendable()),
                money(summary.savings_target()),
            ),
        ));
    }

    // 2. Pace: will the money last until the end of the month?
    if is_current
        && summary.elapsed_days() >= 3
        && summary.spendable() > 0
        && summary.pace() == Pace::Over
    {
        let projected = summary.projected_spend();
        let over = projected - summary.spendable();
        if over > 0 {
            out.push(Insight::new(
                Severity::Warning,
                format!("At this pace you'll overspend by {}", money(over)),
                format!(
                    "Day to day you average {} against the {} your plan allows. Keep each remaining day under {} to finish on budget.",
                    money(summary.average_daily()),
                    money(summary.planned_daily()),
                    money(summary.daily_allowance()),
                ),
            ));
        }
    }

    // 3. Categories over or close to their limits.
    for c in summary.by_category.iter().filter(|c| c.budget > 0) {
        let ratio = c.budget_ratio();
        if ratio > 1.0 {
            out.push(
                Insight::new(
                    Severity::Warning,
                    format!("{} is {} over its budget", c.name, money(c.spent - c.budget)),
                    format!(
                        "{} of {} spent across {} purchases. Move money from another want category or hold off until next month.",
                        money(c.spent),
                        money(c.budget),
                        c.count
                    ),
                )
                .with(InsightAction::ShowCategory(c.category_id)),
            );
        } else if ratio >= 0.85 && c.count > 1 && is_current && summary.days_left() > 5 {
            out.push(
                Insight::new(
                    Severity::Tip,
                    format!(
                        "{} has {} left for {} days",
                        c.name,
                        money(c.budget - c.spent),
                        summary.days_left()
                    ),
                    format!(
                        "You've used {} of this budget with most of the month still ahead.",
                        pct(ratio)
                    ),
                )
                .with(InsightAction::ShowCategory(c.category_id)),
            );
        }
    }

    // 4. Needs and wants against the user's own plan: the limits they set on
    // each kind of category. Groups without any limit have nothing to compare.
    if income > 0 {
        let plan = IncomePlan::of(summary);
        if plan.wants > 0 && summary.wants > plan.wants {
            out.push(Insight::new(
                Severity::Warning,
                format!("Wants are {} over your plan", money(summary.wants - plan.wants)),
                format!(
                    "You've spent {} on wants against the {} your limits allow ({} of income). Holding off on wants until next month protects your savings goal.",
                    money(summary.wants),
                    money(plan.wants),
                    pct(plan.wants as f64 / income as f64),
                ),
            ));
        }
        if plan.needs > 0 && summary.needs > plan.needs {
            out.push(Insight::new(
                Severity::Tip,
                format!("Essentials are {} over your plan", money(summary.needs - plan.needs)),
                format!(
                    "Needs have cost {} against the {} you planned. Fixed costs are where the biggest savings hide: compare your phone, internet and insurance plans, and cancel subscriptions you haven't used this month. If they've simply gone up, raise those limits so the plan stays honest.",
                    money(summary.needs),
                    money(plan.needs),
                ),
            ));
        }
    }

    // 5. Savings goal.
    if income > 0 && summary.savings_goal_pct > 0 {
        let projected_net = income - summary.projected_spend();
        let projected_rate = projected_net as f64 / income as f64;
        let goal = summary.savings_goal_pct as f64 / 100.0;
        if projected_rate < goal && projected_net < summary.savings_target() {
            let (title, detail) = if is_current {
                (
                    format!(
                        "On course to save {} against a {}% goal",
                        pct(projected_rate.max(0.0)),
                        summary.savings_goal_pct
                    ),
                    if summary.moved_to_savings > 0 {
                        format!(
                            "You've moved {} to savings, but at this pace spending will run {} past what's left. Keep to the daily limit so you don't have to take it back out.",
                            money(summary.moved_to_savings),
                            money((summary.savings_target() - projected_net).max(0)),
                        )
                    } else {
                        format!(
                            "Move {} to a separate savings account on payday so it isn't there to spend.",
                            money(summary.savings_target())
                        )
                    },
                )
            } else {
                (
                    format!(
                        "Saved {} against a {}% goal",
                        pct(summary.savings_rate().max(0.0)),
                        summary.savings_goal_pct
                    ),
                    "Next month, transfer your savings first and budget only what's left."
                        .to_string(),
                )
            };
            out.push(Insight::new(Severity::Warning, title, detail));
        }
    }

    // 6. Small want purchases that add up.
    if income > 0 {
        let threshold = income * 3 / 200; // 1.5% of income
        let is_want = |cat: u64| {
            data.category(cat)
                .is_some_and(|c| c.kind == crate::model::CategoryKind::Want)
        };
        let (count, total) = data
            .transactions
            .iter()
            .filter(|t| {
                t.kind == TxKind::Expense
                    && summary.month.contains(t.date)
                    && t.amount <= threshold
                    && is_want(t.category_id)
            })
            .fold((0usize, 0i64), |(n, s), t| (n + 1, s + t.amount));
        if count >= 10 && total * 10 >= summary.spent {
            out.push(Insight::new(
                Severity::Tip,
                format!("{count} small purchases added up to {}", money(total)),
                format!(
                    "Each one was under {}, so none felt like much. Try a weekly cash limit for snacks, coffee and impulse buys.",
                    money(threshold)
                ),
            ));
        }
    }

    // 7. Category growth vs last month.
    if let Some(prev) = previous {
        let factor = if is_current {
            summary.days() as f64 / summary.elapsed_days().max(1) as f64
        } else {
            1.0
        };
        let mut biggest: Option<(String, f64, i64)> = None;
        for c in &summary.by_category {
            let Some(p) = prev
                .by_category
                .iter()
                .find(|p| p.category_id == c.category_id)
            else {
                continue;
            };
            if p.spent <= 0 || c.kind == crate::model::CategoryKind::Need {
                continue;
            }
            let projected = (c.spent as f64 * factor) as i64;
            let growth = projected as f64 / p.spent as f64 - 1.0;
            if growth > 0.3
                && projected - p.spent > income / 50
                && biggest.as_ref().is_none_or(|b| growth > b.1)
            {
                biggest = Some((c.name.clone(), growth, p.spent));
            }
        }
        if let Some((name, growth, prev_spent)) = biggest {
            out.push(Insight::new(
                Severity::Tip,
                format!("{name} is heading {} above last month", pct(growth)),
                format!(
                    "{} spent {} in {}. Check whether something new became a habit.",
                    name,
                    money(prev_spent),
                    prev.month.name()
                ),
            ));
        }
    }

    // 8. Weekend splurges.
    let (weekend, weekday) = summary.weekend_vs_weekday();
    if weekday > 0 && weekend > weekday * 3 / 2 && summary.elapsed_days() >= 7 {
        out.push(Insight::new(
            Severity::Tip,
            "Weekends cost you the most",
            format!(
                "You spend about {} a day on weekends against {} on weekdays. Plan one free activity each weekend and set a cap before you go out.",
                money(weekend),
                money(weekday)
            ),
        ));
    }

    // 9. Credit cards and goals (worked out above).
    out.extend(account_insights);

    // 10. Debit cards showing less than nothing: something wasn't recorded.
    if is_current {
        for a in &data.debit_accounts {
            let balance = debit_balance_on(data, a, today_date(summary));
            if balance < 0 {
                out.push(
                    Insight::new(
                        Severity::Warning,
                        format!("{} shows {} below zero", a.name, money(-balance)),
                        "More went out than Runway knows came in. Update the balance to match your bank app.",
                    )
                    .with(InsightAction::OpenAccounts),
                );
            }
        }
    }

    // 10. Subscriptions eating a noticeable share of pay.
    let subs_total = data.subscriptions_monthly_total();
    if income > 0 && subs_total * 20 >= income {
        let count = data.subscriptions.iter().filter(|s| !s.paused).count();
        out.push(
            Insight::new(
                Severity::Tip,
                format!("Subscriptions take {} of your pay", pct(subs_total as f64 / income as f64)),
                format!(
                    "{count} subscriptions cost {} a month, {} a year. Pause or cancel the ones you didn't use last month.",
                    money(subs_total),
                    money(subs_total * 12)
                ),
            )
            .with(InsightAction::OpenSubscriptions),
        );
    }

    // 11. Money taken back out of savings.
    if summary.taken_from_savings > 0 {
        out.push(
            Insight::new(
                Severity::Tip,
                format!("You took {} out of savings", money(summary.taken_from_savings)),
                "If it covered an emergency, that's what savings are for. Otherwise plan to put it back on your next payday.",
            )
            .with(InsightAction::OpenAccounts),
        );
    }

    // 12. Budgets that don't fit inside the plan.
    let budgets = summary.total_budgets();
    if budgets > 0 && summary.spendable() > 0 && budgets > summary.spendable() {
        out.push(
            Insight::new(
                Severity::Warning,
                "Your category budgets add up to more than you can spend",
                format!(
                    "They total {} but your income leaves {} after your savings goal and any loan payments. Lower a few limits on the Budgets page so the plan fits.",
                    money(budgets),
                    money(summary.spendable())
                ),
            ),
        );
    } else if budgets == 0 && data.settings.salary > 0 {
        out.push(
            Insight::new(
                Severity::Tip,
                "Give each category a limit",
                "A limit per category turns a vague total into a clear yes or no at the till. Set them on the Budgets page and your plan for your income fills in as you go.",
            ),
        );
    }

    // Positive reinforcement when nothing needs attention.
    if !out.iter().any(|i| i.severity <= Severity::Warning) && income > 0 {
        let detail = if is_current {
            format!(
                "{} of your {} plan is left with {} days to go. Keep each day under {} and you'll finish the month with your savings intact.",
                money(summary.remaining()),
                money(summary.spendable()),
                summary.days_left(),
                money(summary.daily_allowance()),
            )
        } else {
            format!(
                "You kept {} of your income this month.",
                money(summary.net())
            )
        };
        out.push(Insight::new(Severity::Good, "Spending is on plan", detail));
    }

    out.sort_by_key(|i| i.severity);
    out
}

/// The current day of a current-month summary (or its first day otherwise).
fn today_date(summary: &MonthSummary) -> NaiveDate {
    match summary.timing {
        MonthTiming::Current { today } => summary.month.day(today),
        _ => summary.month.first_day(),
    }
}

fn when(due: NaiveDate, days: i64) -> String {
    match days {
        0 => "today".to_string(),
        1 => "tomorrow".to_string(),
        n => format!("in {n} days ({})", due.format("%b %-d")),
    }
}

fn card_insights(data: &AppData, summary: &MonthSummary, today: NaiveDate, money: &dyn Fn(i64) -> String) -> Vec<Insight> {
    let mut out = Vec::new();
    let cards = card_statuses(data, today, summary.month);

    // Can the debit cards pay the bills due in the next two weeks? Counts any
    // payday that lands before the last of those due dates.
    let due_soon: Vec<_> = cards
        .iter()
        .filter(|c| c.overdue.is_some() || (!c.statement_open && c.amount_due > 0 && c.days_until_due <= 14))
        .collect();
    let owed_soon: i64 = due_soon
        .iter()
        .map(|c| c.overdue.map(|(_, u)| u).unwrap_or(0) + if c.statement_open { 0 } else { c.amount_due })
        .sum();
    let last_due = due_soon.iter().map(|c| c.next_due).max().unwrap_or(today);
    let debit_by_due: i64 = data
        .debit_accounts
        .iter()
        .map(|a| debit_balance_expected(data, a, today, last_due).max(0))
        .sum();
    let debit_covers = !data.debit_accounts.is_empty() && owed_soon > 0 && debit_by_due >= owed_soon;
    if !data.debit_accounts.is_empty() && owed_soon > debit_by_due {
        out.push(
            Insight::new(
                Severity::Warning,
                "Your debit cards won't cover the bills due soon",
                format!(
                    "{} of bills is due by {}, but your debit cards will hold about {} by then. Pay the biggest bill first, buy only essentials on credit, and move money from savings only if you must.",
                    money(owed_soon),
                    last_due.format("%b %-d"),
                    money(debit_by_due)
                ),
            )
            .with(InsightAction::OpenAccounts),
        );
    }

    for c in &cards {
        let interest = if c.monthly_interest > 0 {
            format!(" Carrying the balance costs about {} a month in interest.", money(c.monthly_interest))
        } else {
            String::new()
        };
        let in_full = if c.pay_later {
            "Pay the whole bill on time to avoid late fees."
        } else {
            "Pay the full statement, not the minimum."
        };
        if let Some((due, unpaid)) = c.overdue {
            out.push(
                Insight::new(
                    Severity::Critical,
                    format!("{} payment of {} was due {}", c.name, money(unpaid), due.format("%b %-d")),
                    format!(
                        "Pay it now to limit late fees.{interest} Already paid? Record the payment so Runway stops counting it as owed."
                    ),
                )
                .with(InsightAction::RecordPayment(c.card_id)),
            );
        } else if c.amount_due > 0 && c.days_until_due <= 7 {
            out.push(
                Insight::new(
                    Severity::Warning,
                    format!("{}: {} due {}", c.name, money(c.amount_due), when(c.next_due, c.days_until_due)),
                    if debit_covers {
                        format!(
                            "{in_full} Your debit cards can cover it and still keep {} after all bills due soon.{interest}",
                            money(debit_by_due - owed_soon)
                        )
                    } else {
                        format!("{in_full}{interest}")
                    },
                )
                .with(InsightAction::RecordPayment(c.card_id)),
            );
        }
        let pct = (c.utilization * 100.0).round();
        if c.utilization >= 0.9 {
            out.push(
                Insight::new(
                    Severity::Warning,
                    format!("{} is {pct:.0}% used", c.name),
                    format!(
                        "Only {} of credit is left. Stop using it until you've paid it down.",
                        money(c.available)
                    ),
                )
                .with(InsightAction::RecordPayment(c.card_id)),
            );
        } else if c.utilization > HEALTHY_UTILIZATION && !c.pay_later {
            let healthy = (c.limit as f64 * HEALTHY_UTILIZATION) as i64;
            out.push(
                Insight::new(
                    Severity::Tip,
                    format!("{} is {pct:.0}% used", c.name),
                    format!(
                        "Keeping each card under 30% of its limit ({}) helps your credit score. Paying {} would get it there.",
                        money(healthy),
                        money(c.balance - healthy)
                    ),
                )
                .with(InsightAction::RecordPayment(c.card_id)),
            );
        }
    }

    // Bills due before the month ends get paid from what's left of this month's
    // pay: pay minus cash spending, card payments already made and savings moved.
    // (Purchases on a later statement are next month's pay's job.)
    let month_end = summary.month.day(summary.days());
    let due_this_month: i64 = cards
        .iter()
        .filter(|c| c.next_due <= month_end)
        .map(|c| c.amount_due)
        .chain(cards.iter().filter_map(|c| c.overdue.map(|(_, unpaid)| unpaid)))
        .sum();
    if due_this_month > 0 && summary.income() > 0 {
        let cash_left = summary.income() - (summary.spent - summary.card_spent) - summary.card_payments
            - summary.moved_to_savings
            + summary.taken_from_savings;
        if due_this_month > cash_left {
            out.push(
                Insight::new(
                    Severity::Critical,
                    "Bills due this month are more than the pay you have left",
                    format!(
                        "{} is due by {}, but only about {} of this month's pay is left. Pay what you can before each due date, keep to essentials, and don't buy anything more on credit.",
                        money(due_this_month),
                        month_end.format("%b %-d"),
                        money(cash_left.max(0))
                    ),
                )
                .with(InsightAction::OpenAccounts),
            );
        }
    }
    out
}

/// Loan payments missed or due within a week.
fn loan_insights(data: &AppData, today: NaiveDate, money: &dyn Fn(i64) -> String) -> Vec<Insight> {
    let mut out = Vec::new();
    for l in crate::loans::loan_statuses(data, today) {
        if let Some((due, late)) = l.overdue {
            out.push(
                Insight::new(
                    Severity::Critical,
                    format!("{} payment of {} was due {}", l.name, money(late), due.format("%b %-d")),
                    "Pay it now to limit late fees. Already paid? Record the payment so Runway stops counting it as owed.",
                )
                .with(InsightAction::OpenAccounts),
            );
        } else if let Some((due, left)) = l.next.filter(|(due, _)| (*due - today).num_days() <= 7) {
            out.push(
                Insight::new(
                    Severity::Warning,
                    format!("{}: {} due {}", l.name, money(left), due.format("%b %-d")),
                    "It's already set aside from this month's plan. Keep it in the account you pay from.",
                )
                .with(InsightAction::OpenAccounts),
            );
        }
    }
    out
}

fn goal_insights(data: &AppData, summary: &MonthSummary, today: NaiveDate, money: &dyn Fn(i64) -> String) -> Vec<Insight> {
    let mut out = Vec::new();
    let goals = goal_statuses(data, today, summary.month);
    for g in &goals {
        match g.state {
            GoalState::Behind => {
                let by = g.deadline.map(|d| d.format("%B %Y").to_string()).unwrap_or_default();
                out.push(
                    Insight::new(
                        Severity::Warning,
                        format!("{} is behind schedule", g.name),
                        format!(
                            "{} of {} saved. Put aside {} a month to reach it by {by}.",
                            money(g.saved),
                            money(g.target),
                            money(g.monthly_needed.unwrap_or(g.remaining)),
                        ),
                    )
                    .with(InsightAction::OpenGoals),
                );
            }
            GoalState::Missed => out.push(
                Insight::new(
                    Severity::Tip,
                    format!("{}'s date has passed", g.name),
                    format!(
                        "You got {:.0}% of the way. Set a new date and Runway will work out the monthly amount.",
                        g.progress * 100.0
                    ),
                )
                .with(InsightAction::OpenGoals),
            ),
            GoalState::Reached if g.this_month > 0 => out.push(Insight::new(
                Severity::Good,
                format!("You reached {}", g.name),
                format!("{} saved. Pick the next thing to save for.", money(g.saved)),
            )),
            _ => {}
        }
    }
    let need = monthly_need(&goals);
    let set_aside = summary.savings_target();
    if need > set_aside && summary.income() > 0 {
        let pct = (need as f64 / summary.income() as f64 * 100.0).ceil();
        out.push(
            Insight::new(
                Severity::Warning,
                format!("Your goals need {} a month", money(need)),
                format!(
                    "Your savings goal only sets aside {}. Raise it to {pct:.0}% in Settings or give a goal more time.",
                    money(set_aside)
                ),
            )
            .with(InsightAction::OpenSettings),
        );
    }
    if data.has_savings() && set_aside > 0 {
        let moved = summary.moved_to_savings - summary.taken_from_savings;
        if moved < set_aside && summary.days_left() > 0 {
            out.push(
                Insight::new(
                    Severity::Tip,
                    format!("Move {} more to savings this month", money(set_aside - moved)),
                    format!(
                        "So far {} has gone into savings against a {} goal. Transfer it now, before it gets spent.",
                        money(moved.max(0)),
                        money(set_aside)
                    ),
                )
                .with(InsightAction::OpenAccounts),
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AppData, TxInput};
    use crate::month::YearMonth;
    use chrono::NaiveDate;

    fn d(m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, m, day).unwrap()
    }

    fn base() -> AppData {
        let mut data = AppData::default();
        data.settings.salary = 3_000_000;
        data.settings.onboarded = true;
        data
    }

    fn spend(data: &mut AppData, m: u32, day: u32, amount: i64, cat: u64) {
        data.add_transaction(TxInput {
            kind: TxKind::Expense,
            amount,
            category_id: cat,
            date: d(m, day),
            note: String::new(),
        account: None,
        goal: None,
        debit: None,
        recipient: None,
        })
        .unwrap();
    }

    fn run(data: &AppData, today: NaiveDate) -> Vec<Insight> {
        let m = YearMonth::of(today);
        let s = MonthSummary::compute(data, m, today);
        let p = MonthSummary::compute(data, m.prev(), today);
        generate(data, &s, Some(&p))
    }

    fn titles(v: &[Insight]) -> Vec<String> {
        v.iter().map(|i| i.title.clone()).collect()
    }

    #[test]
    fn missing_salary_is_flagged() {
        let mut data = AppData::default();
        spend(&mut data, 12, 1, 100, 1);
        let v = run(&data, d(12, 2));
        assert_eq!(v[0].action, Some(InsightAction::OpenSettings));
    }

    #[test]
    fn empty_month_prompts_logging() {
        let v = run(&base(), d(12, 2));
        assert!(
            v.iter()
                .any(|i| i.action == Some(InsightAction::AddExpense))
        );
    }

    #[test]
    fn spending_beyond_income_is_critical() {
        let mut data = base();
        spend(&mut data, 12, 3, 3_100_000, 1);
        let v = run(&data, d(12, 10));
        assert_eq!(v[0].severity, Severity::Critical);
        assert!(
            v[0].title.contains("more than you earned"),
            "{:?}",
            titles(&v)
        );
    }

    #[test]
    fn fast_pace_warns_with_daily_limit() {
        let mut data = base();
        // Plan = 24,000; by day 10 of 31 even pace is ~7,742. Spend 1,200 a day.
        for day in 1..=10 {
            spend(&mut data, 12, day, 120_000, 2);
        }
        let v = run(&data, d(12, 10));
        assert!(
            v.iter().any(|i| i.title.starts_with("At this pace")),
            "{:?}",
            titles(&v)
        );
    }

    #[test]
    fn over_budget_category() {
        let mut data = base();
        data.categories
            .iter_mut()
            .find(|c| c.id == 5)
            .unwrap()
            .budget = 100_000;
        spend(&mut data, 12, 2, 150_000, 5);
        let v = run(&data, d(12, 20));
        let hit = v
            .iter()
            .find(|i| i.action == Some(InsightAction::ShowCategory(5)))
            .unwrap();
        assert!(hit.title.contains("over its budget"));
    }

    #[test]
    fn wants_over_the_users_own_plan() {
        let mut data = base();
        spend(&mut data, 12, 2, 1_200_000, 6); // 40% of income on shopping
        // No limits on wants: there is no plan to be over.
        let v = run(&data, d(12, 30));
        assert!(!v.iter().any(|i| i.title.starts_with("Wants are")), "{:?}", titles(&v));

        for (cat, budget) in [(5, 300_000), (6, 500_000)] {
            data.categories.iter_mut().find(|c| c.id == cat).unwrap().budget = budget;
        }
        let v = run(&data, d(12, 30));
        let hit = v
            .iter()
            .find(|i| i.title.starts_with("Wants are"))
            .unwrap_or_else(|| panic!("{:?}", titles(&v)));
        assert_eq!(hit.severity, Severity::Warning);
        assert!(hit.title.contains("4,000"), "{}", hit.title);
    }

    #[test]
    fn needs_over_the_users_own_plan() {
        let mut data = base();
        data.categories.iter_mut().find(|c| c.id == 1).unwrap().budget = 1_000_000;
        spend(&mut data, 12, 1, 1_000_000, 1);
        let v = run(&data, d(12, 20));
        assert!(!v.iter().any(|i| i.title.starts_with("Essentials")), "{:?}", titles(&v));
        spend(&mut data, 12, 5, 200_000, 2); // groceries, a need without its own limit
        let v = run(&data, d(12, 20));
        assert!(
            v.iter().any(|i| i.title.starts_with("Essentials are") && i.severity == Severity::Tip),
            "{:?}",
            titles(&v)
        );
    }

    #[test]
    fn small_purchases_are_noticed() {
        let mut data = base();
        for day in 1..=10 {
            spend(&mut data, 12, day, 30_000, 5); // 300 each, under 1.5% (450)
        }
        let v = run(&data, d(12, 25));
        assert!(
            v.iter().any(|i| i.title.contains("small purchases")),
            "{:?}",
            titles(&v)
        );
    }

    #[test]
    fn calm_month_gets_positive_note() {
        let mut data = base();
        for (cat, budget) in [(1, 1_200_000), (2, 400_000), (5, 300_000)] {
            data.categories
                .iter_mut()
                .find(|c| c.id == cat)
                .unwrap()
                .budget = budget;
        }
        spend(&mut data, 12, 1, 1_000_000, 1);
        spend(&mut data, 12, 3, 100_000, 2);
        let v = run(&data, d(12, 15));
        assert!(
            v.iter().all(|i| i.severity > Severity::Warning),
            "{:?}",
            titles(&v)
        );
        assert!(v.iter().any(|i| i.severity == Severity::Good));
    }

    #[test]
    fn sorted_by_severity() {
        let mut data = base();
        spend(&mut data, 12, 3, 3_100_000, 6);
        let v = run(&data, d(12, 10));
        assert!(v.windows(2).all(|w| w[0].severity <= w[1].severity));
    }

    fn add_card(data: &mut AppData, limit: i64) -> u64 {
        data.add_card(crate::model::CardInput {
            name: "Visa".into(),
            limit,
            due_day: 22,
            statement_day: Some(1),
            apr_bps: 2400,
            opening_balance: 0,
            opening_date: d(11, 1),
            opening_billed: None,
        })
        .unwrap()
    }

    fn on_card(data: &mut AppData, m: u32, day: u32, amount: i64, card: u64) {
        data.add_transaction(TxInput {
            kind: TxKind::Expense,
            amount,
            category_id: 5,
            date: d(m, day),
            note: String::new(),
            account: Some(card),
            goal: None,
            debit: None,
            recipient: None,
        })
        .unwrap();
    }

    #[test]
    fn card_due_soon_and_overdue() {
        let mut data = base();
        let visa = add_card(&mut data, 10_000_000);
        on_card(&mut data, 11, 20, 200_000, visa); // closes Dec 1, due Dec 22
        let soon = run(&data, d(12, 19));
        let hit = soon.iter().find(|i| i.action == Some(InsightAction::RecordPayment(visa))).unwrap();
        assert_eq!(hit.severity, Severity::Warning);
        assert!(hit.title.contains("due in 3 days"), "{:?}", titles(&soon));
        let late = run(&data, d(12, 24));
        assert_eq!(late[0].severity, Severity::Critical);
        assert!(late[0].title.contains("was due Dec 22"), "{:?}", titles(&late));
    }

    #[test]
    fn pay_later_gets_no_credit_card_tips() {
        use crate::wallet::{WalletKind, wallet};
        let mut data = base();
        let visa = add_card(&mut data, 1_000_000);
        on_card(&mut data, 11, 20, 500_000, visa); // due Dec 22
        let today = d(12, 18);
        let bill = |v: &[Insight]| v.iter().find(|i| i.title.starts_with("Visa: ")).unwrap().detail.clone();
        let as_card = run(&data, today);
        assert!(as_card.iter().any(|i| i.title == "Visa is 50% used"));
        assert!(bill(&as_card).contains("not the minimum"));
        data.set_pay_later(visa, true).unwrap();
        let v = run(&data, today);
        assert!(!v.iter().any(|i| i.title == "Visa is 50% used"), "{:?}", titles(&v));
        assert!(bill(&v).starts_with("Pay the whole bill on time"));
        // Same bill, same money kept for it, under its own kind.
        let status = &crate::accounts::card_statuses(&data, today, YearMonth::of(today))[0];
        assert_eq!((status.amount_due, status.pay_later), (500_000, true));
        assert_eq!(wallet(&data)[0].kind, WalletKind::PayLater);
        assert!(crate::ai::snapshot(&data, today).to_string().contains("buy now, pay later"));
        // Survives saving; older files are credit cards.
        let mut json = serde_json::to_value(&data).unwrap();
        assert!(serde_json::from_value::<AppData>(json.clone()).unwrap().is_pay_later(Some(visa)));
        json["cards"][0].as_object_mut().unwrap().remove("pay_later");
        assert!(!serde_json::from_value::<AppData>(json).unwrap().is_pay_later(Some(visa)));
    }

    #[test]
    fn high_utilization_and_bills_beyond_pay() {
        let mut data = base();
        let visa = add_card(&mut data, 1_000_000);
        on_card(&mut data, 11, 20, 950_000, visa); // on the Dec 1 statement, due Dec 22
        let v = run(&data, d(12, 10));
        assert!(v.iter().any(|i| i.title == "Visa is 95% used"), "{:?}", titles(&v));
        // 30,000 of pay easily covers the 9,500 bill.
        assert!(!v.iter().any(|i| i.title.starts_with("Bills due this month")));
        spend(&mut data, 12, 6, 2_200_000, 1); // cash spending leaves 8,000
        let v = run(&data, d(12, 10));
        assert!(v.iter().any(|i| i.title.starts_with("Bills due this month")), "{:?}", titles(&v));
        // This month's purchases are next month's bill: they don't trigger it.
        let mut later = base();
        let card = add_card(&mut later, 10_000_000);
        on_card(&mut later, 12, 5, 2_900_000, card);
        assert!(!run(&later, d(12, 10)).iter().any(|i| i.title.starts_with("Bills due this month")));
    }

    #[test]
    fn debit_cover_for_card_bills() {
        let mut data = base();
        let visa = add_card(&mut data, 10_000_000);
        on_card(&mut data, 11, 20, 500_000, visa); // billed Dec 1, due Dec 22
        let input = crate::debit::DebitInput { name: "BPI Debit".into(), paydays: vec![], kind: crate::debit::AccountKind::Bank };
        let debit = data.add_debit(input, 100_000, d(12, 1)).unwrap();
        let short = run(&data, d(12, 19));
        assert!(
            short.iter().any(|i| i.title == "Your debit cards won't cover the bills due soon"),
            "{:?}",
            titles(&short)
        );
        data.set_debit_balance(debit, 900_000, d(12, 19)).unwrap();
        let covered = run(&data, d(12, 19));
        assert!(!covered.iter().any(|i| i.title.starts_with("Your debit cards won't")));
        let due = covered.iter().find(|i| i.action == Some(InsightAction::RecordPayment(visa))).unwrap();
        assert!(due.detail.contains("can cover it and still keep ₱4,000"), "{}", due.detail);
    }

    #[test]
    fn goals_that_outgrow_the_savings_goal() {
        let mut data = base();
        data.add_goal(
            crate::model::GoalInput {
                name: "Car".into(),
                target: 50_000_000,
                deadline: Some(NaiveDate::from_ymd_opt(2027, 12, 1).unwrap()),
                starting_amount: 0,
            },
            d(12, 1),
        )
        .unwrap();
        spend(&mut data, 12, 2, 100, 2);
        let v = run(&data, d(12, 10));
        let hit = v.iter().find(|i| i.title.starts_with("Your goals need")).unwrap();
        assert_eq!(hit.action, Some(InsightAction::OpenSettings));
    }
}
