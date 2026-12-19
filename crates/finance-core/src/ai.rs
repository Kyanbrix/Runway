//! AI review of the month: builds the request for a language model from a
//! snapshot of the user's finances and turns its answer into insights.
//!
//! The HTTP call itself happens in the Tauri shell (which holds the API key).
//! The snapshot has figures only: category, card, goal and subscription names
//! and amounts, never transaction notes.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::accounts::{card_statuses, savings_statuses};
use crate::analysis::{MonthSummary, Pace, month_totals};
use crate::debit::debit_statuses;
use crate::goals::goal_statuses;
use crate::insights::{Insight, InsightAction, Severity, generate as generate_insights};
use crate::model::{AppData, TxKind};
use crate::month::YearMonth;

/// The model used when none is configured: a mid-priced tier.
pub const DEFAULT_MODEL: &str = "gpt-6.2-sol";
/// Enough for six suggestions plus some reasoning.
const MAX_OUTPUT_TOKENS: u32 = 4000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiSeverity {
    Critical,
    Warning,
    Tip,
    Good,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiSuggestion {
    pub severity: AiSeverity,
    pub title: String,
    pub detail: String,
    /// One of the actions named in the instructions, e.g. `pay_card`.
    #[serde(default)]
    pub action: String,
    /// The card to pay, by name, when `action` is `pay_card`.
    #[serde(default)]
    pub card: String,
}

/// The last AI review, kept so it doesn't cost a request on every launch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiReview {
    pub month: YearMonth,
    pub created: NaiveDate,
    pub model: String,
    pub summary: String,
    pub suggestions: Vec<AiSuggestion>,
}

impl AiSuggestion {
    pub fn to_insight(&self, data: &AppData) -> Insight {
        let severity = match self.severity {
            AiSeverity::Critical => Severity::Critical,
            AiSeverity::Warning => Severity::Warning,
            AiSeverity::Tip => Severity::Tip,
            AiSeverity::Good => Severity::Good,
        };
        let action = match self.action.as_str() {
            "pay_card" => Some(
                data.cards
                    .iter()
                    .find(|c| c.name.eq_ignore_ascii_case(self.card.trim()))
                    .map(|c| InsightAction::RecordPayment(c.id))
                    .unwrap_or(InsightAction::OpenAccounts),
            ),
            "open_accounts" => Some(InsightAction::OpenAccounts),
            "review_budgets" => Some(InsightAction::SuggestBudgets),
            "open_goals" => Some(InsightAction::OpenGoals),
            "open_subscriptions" => Some(InsightAction::OpenSubscriptions),
            "add_expense" => Some(InsightAction::AddExpense),
            "open_settings" => Some(InsightAction::OpenSettings),
            _ => None,
        };
        Insight { severity, title: self.title.clone(), detail: self.detail.clone(), action }
    }
}

const INSTRUCTIONS: &str = "You are the money coach inside Runway, a budgeting app used by one person in the Philippines. \
They earn a monthly salary and tend to overspend without noticing, mostly on credit cards. Their goals: stay inside the monthly budget, \
pay every credit card in full and on time, never go into debt, and build savings.

You get a JSON snapshot of their finances. All amounts are Philippine pesos. Dates are YYYY-MM-DD and `today` is given. \
`rule_alerts` are alerts the app already shows. Don't repeat them word for word: confirm, rank or connect them, and add what simple rules miss, \
such as which bill to pay first and from which debit card, what to cut and by how much, paydays versus due dates, \
trade-offs between goals, and whether a goal deadline is realistic.

Rules:
- Use only the numbers in the snapshot. Never invent transactions, balances, rates or merchants. If something important is missing (for example no salary set), say what to add.
- Be specific: name the category, card or goal and give peso amounts and dates. Round to whole pesos and write them like ₱1,250.
- Make decisions, not generic advice. Each suggestion is one concrete action for the next few days, with the reason in numbers.
- Priorities: avoid interest and late fees first, then stay within this month's budget, then savings and goals.
- Paying a credit card from a debit card is a transfer, not spending. Card purchases already counted as spending when made. Daily allowance already sets aside subscriptions still to come.
- Plain, warm, direct English. Sentence case. No emojis, no markdown, no jargon.
- Give 3 to 6 suggestions, most important first. Titles under 70 characters, details under 280.
- severity: critical = act now to avoid fees or debt; warning = heading for trouble this month; tip = an improvement; good = something going well worth keeping (at most one).
- action: the screen that helps act on it. pay_card (set card to the exact card name), open_accounts, review_budgets, open_goals, open_subscriptions, add_expense, open_settings, or none. card is an empty string unless action is pay_card.
- summary: one or two sentences on the overall picture this month.";

fn pesos(cents: i64) -> i64 {
    (cents as f64 / 100.0).round() as i64
}

fn pace_name(pace: Pace) -> &'static str {
    match pace {
        Pace::Under => "under pace",
        Pace::OnTrack => "on track",
        Pace::Over => "over pace",
        Pace::Overspent => "already over the whole plan",
    }
}

/// Figures the model needs, for the current month as of `today`.
pub fn snapshot(data: &AppData, today: NaiveDate) -> Value {
    let month = YearMonth::of(today);
    let summary = MonthSummary::compute(data, month, today);
    let prev = MonthSummary::compute(data, month.prev(), today);
    let rule_alerts: Vec<Value> = generate_insights(data, &summary, Some(&prev))
        .into_iter()
        .map(|i| json!({ "level": format!("{:?}", i.severity).to_lowercase(), "title": i.title, "detail": i.detail }))
        .collect();

    let categories: Vec<Value> = summary
        .by_category
        .iter()
        .filter(|c| c.spent > 0 || c.budget > 0)
        .map(|c| {
            let last = prev.by_category.iter().find(|p| p.category_id == c.category_id).map(|p| p.spent).unwrap_or(0);
            json!({
                "name": c.name,
                "kind": format!("{:?}", c.kind).to_lowercase(),
                "spent": pesos(c.spent),
                "budget": pesos(c.budget),
                "purchases": c.count,
                "last_month_spent": pesos(last),
            })
        })
        .collect();

    let mut biggest: Vec<_> = data
        .transactions
        .iter()
        .filter(|t| t.kind == TxKind::Expense && month.contains(t.date))
        .collect();
    biggest.sort_by_key(|t| std::cmp::Reverse(t.amount));
    let biggest: Vec<Value> = biggest
        .iter()
        .take(8)
        .map(|t| {
            json!({
                "date": t.date,
                "amount": pesos(t.amount),
                "category": data.category(t.category_id).map(|c| c.name.as_str()).unwrap_or("Other"),
                "paid_with": t.account.and_then(|a| data.card(a)).map(|c| c.name.as_str())
                    .or_else(|| t.debit.and_then(|a| data.debit_account(a)).map(|a| a.name.as_str()))
                    .unwrap_or("cash"),
                "subscription": t.subscription.is_some(),
            })
        })
        .collect();

    let cards: Vec<Value> = card_statuses(data, today, month)
        .into_iter()
        .map(|c| {
            json!({
                "name": c.name,
                "limit": pesos(c.limit),
                "owed_now": pesos(c.balance),
                "used_pct": (c.utilization * 100.0).round(),
                "next_due": c.next_due,
                "billing_date_for_next_due": c.statement_close,
                "still_collecting_purchases": c.statement_open,
                "to_pay_by_next_due": pesos(c.amount_due),
                "overdue": c.overdue.map(|(d, left)| json!({ "was_due": d, "unpaid": pesos(left) })),
                "yearly_interest_pct": data.cards.iter().find(|x| x.id == c.card_id).map(|x| x.apr_bps as f64 / 100.0),
                "bought_this_month": pesos(c.month_purchases),
            })
        })
        .collect();

    let debit: Vec<Value> = debit_statuses(data, today, month)
        .into_iter()
        .map(|a| {
            json!({
                "name": a.name,
                "balance": pesos(a.balance),
                "next_payday": a.next_payday.filter(|_| a.payday_amount > 0),
                "payday_amount": pesos(a.payday_amount),
                "in_this_month": pesos(a.month_in),
                "out_this_month": pesos(a.month_out),
            })
        })
        .collect();

    let goals: Vec<Value> = goal_statuses(data, today, month)
        .into_iter()
        .map(|g| {
            json!({
                "name": g.name,
                "target": pesos(g.target),
                "saved": pesos(g.saved),
                "deadline": g.deadline,
                "needs_per_month": g.monthly_needed.map(pesos),
                "saved_this_month": pesos(g.this_month),
                "state": g.state.label(),
            })
        })
        .collect();

    let subscriptions: Vec<Value> = data
        .subscriptions
        .iter()
        .filter(|s| !s.paused)
        .map(|s| json!({ "name": s.name, "monthly": pesos(s.amount), "billing_day": s.billing_day }))
        .collect();

    let history: Vec<Value> = month_totals(data, &month.prev().trailing(3))
        .into_iter()
        .map(|t| json!({ "month": t.month.label(), "income": pesos(t.income), "spent": pesos(t.spent) }))
        .collect();

    json!({
        "today": today,
        "month": month.label(),
        "days_left_in_month": summary.days_left(),
        "monthly_take_home_pay": pesos(summary.salary),
        "extra_income_this_month": pesos(summary.extra_income),
        "savings_goal_pct": summary.savings_goal_pct,
        "spending_plan": pesos(summary.spendable()),
        "spent_this_month": pesos(summary.spent),
        "left_in_plan": pesos(summary.remaining()),
        "on_credit_cards_this_month": pesos(summary.card_spent),
        "fixed_payments_this_month": pesos(summary.large_spent()),
        "subscriptions_still_to_come": pesos(summary.upcoming_total()),
        "daily_allowance_from_now": pesos(summary.daily_allowance()),
        "projected_month_spend": pesos(summary.projected_spend()),
        "pace": pace_name(summary.pace()),
        "moved_to_savings_this_month": pesos(summary.moved_to_savings),
        "taken_from_savings_this_month": pesos(summary.taken_from_savings),
        "paid_to_cards_this_month": pesos(summary.card_payments),
        "categories": categories,
        "biggest_purchases_this_month": biggest,
        "credit_cards": cards,
        "debit_cards": debit,
        "savings_total": pesos(savings_statuses(data, month).iter().map(|a| a.balance).sum()),
        "goals": goals,
        "subscriptions": subscriptions,
        "previous_months": history,
        "rule_alerts": rule_alerts,
    })
}

/// The JSON body for OpenAI's Responses API. The shell fills in the model.
pub fn request_body(data: &AppData, today: NaiveDate, model: &str) -> Value {
    let suggestion = json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["severity", "title", "detail", "action", "card"],
        "properties": {
            "severity": { "type": "string", "enum": ["critical", "warning", "tip", "good"] },
            "title": { "type": "string" },
            "detail": { "type": "string" },
            "action": {
                "type": "string",
                "enum": ["pay_card", "open_accounts", "review_budgets", "open_goals", "open_subscriptions", "add_expense", "open_settings", "none"]
            },
            "card": { "type": "string" }
        }
    });
    json!({
        "model": model,
        "instructions": INSTRUCTIONS,
        "input": snapshot(data, today).to_string(),
        "max_output_tokens": MAX_OUTPUT_TOKENS,
        "store": false,
        "text": {
            "format": {
                "type": "json_schema",
                "name": "money_review",
                "strict": true,
                "schema": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["summary", "suggestions"],
                    "properties": {
                        "summary": { "type": "string" },
                        "suggestions": { "type": "array", "items": suggestion }
                    }
                }
            }
        }
    })
}

#[derive(Deserialize)]
struct Answer {
    summary: String,
    suggestions: Vec<AiSuggestion>,
}

/// Reads a Responses API reply into a review for `today`'s month.
pub fn parse_response(raw: &str, today: NaiveDate) -> Result<AiReview, String> {
    let reply: Value = serde_json::from_str(raw).map_err(|_| "The AI service sent an answer Runway couldn't read.".to_string())?;
    if let Some(err) = reply.get("error").filter(|e| !e.is_null()) {
        let msg = err.get("message").and_then(Value::as_str).unwrap_or("unknown error");
        return Err(format!("The AI service said: {msg}"));
    }
    if reply.get("status").and_then(Value::as_str) == Some("incomplete") {
        return Err("The AI's answer was cut off. Try again.".into());
    }
    let content = reply
        .get("output")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|o| o.get("type").and_then(Value::as_str) == Some("message"))
        .flat_map(|o| o.get("content").and_then(Value::as_array).cloned().unwrap_or_default());
    let mut text = None;
    for c in content {
        match c.get("type").and_then(Value::as_str) {
            Some("output_text") => text = c.get("text").and_then(Value::as_str).map(str::to_string),
            Some("refusal") => return Err("The AI declined to review this month.".into()),
            _ => {}
        }
    }
    let text = text.ok_or_else(|| "The AI didn't send any suggestions. Try again.".to_string())?;
    let answer: Answer = serde_json::from_str(&text).map_err(|_| "The AI's suggestions were malformed. Try again.".to_string())?;
    let model = reply.get("model").and_then(Value::as_str).unwrap_or(DEFAULT_MODEL).to_string();
    let suggestions = answer
        .suggestions
        .into_iter()
        .filter(|s| !s.title.trim().is_empty())
        .take(6)
        .collect();
    Ok(AiReview { month: YearMonth::of(today), created: today, model, summary: answer.summary, suggestions })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample::sample_data;

    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 19).unwrap()
    }

    #[test]
    fn snapshot_has_figures_but_no_notes() {
        let mut data = sample_data(today());
        data.transactions[0].note = "secret note about my sister".into();
        let body = request_body(&data, today(), DEFAULT_MODEL);
        let input = body["input"].as_str().unwrap();
        assert!(!input.contains("secret note"));
        let snap: Value = serde_json::from_str(input).unwrap();
        assert_eq!(snap["month"], "December 2026");
        assert!(snap["credit_cards"].as_array().unwrap().len() == 2);
        assert!(snap["debit_cards"][0]["name"] == "BPI Debit");
        assert!(snap["spending_plan"].as_i64().unwrap() > 0);
        assert_eq!(body["model"], DEFAULT_MODEL);
        assert_eq!(body["text"]["format"]["strict"], true);
    }

    #[test]
    fn parses_an_answer_into_insights() {
        let data = sample_data(today());
        let answer = json!({
            "summary": "You're on track, but Mastercard is due soon.",
            "suggestions": [
                { "severity": "critical", "title": "Pay Mastercard by Dec 22", "detail": "Pay ₱5,777 from BPI Debit.", "action": "pay_card", "card": "mastercard" },
                { "severity": "tip", "title": "Trim eating out", "detail": "Keep it to ₱300 a day.", "action": "review_budgets", "card": "" },
                { "severity": "good", "title": "", "detail": "dropped", "action": "none", "card": "" }
            ]
        });
        let raw = json!({
            "status": "completed",
            "model": "gpt-6.2-sol-2026-11-01",
            "output": [
                { "type": "reasoning", "summary": [] },
                { "type": "message", "content": [{ "type": "output_text", "text": answer.to_string() }] }
            ]
        });
        let review = parse_response(&raw.to_string(), today()).unwrap();
        assert_eq!(review.month, YearMonth::new(2026, 12));
        assert_eq!(review.model, "gpt-6.2-sol-2026-11-01");
        assert_eq!(review.suggestions.len(), 2);
        let master = data.cards.iter().find(|c| c.name == "Mastercard").unwrap().id;
        let first = review.suggestions[0].to_insight(&data);
        assert_eq!((first.severity, first.action), (Severity::Critical, Some(InsightAction::RecordPayment(master))));
        assert_eq!(review.suggestions[1].to_insight(&data).action, Some(InsightAction::SuggestBudgets));
    }

    #[test]
    fn errors_are_readable() {
        let err = json!({ "error": { "message": "Incorrect API key provided" } }).to_string();
        assert_eq!(parse_response(&err, today()).unwrap_err(), "The AI service said: Incorrect API key provided");
        let cut = json!({ "status": "incomplete", "output": [] }).to_string();
        assert!(parse_response(&cut, today()).unwrap_err().contains("cut off"));
        let refusal = json!({ "status": "completed", "output": [{ "type": "message", "content": [{ "type": "refusal", "refusal": "no" }] }] });
        assert!(parse_response(&refusal.to_string(), today()).unwrap_err().contains("declined"));
        assert!(parse_response("not json", today()).is_err());
    }
}
