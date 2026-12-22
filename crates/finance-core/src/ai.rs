//! The AI assistant: a chat about the user's money with a language model.
//!
//! The HTTP call happens outside this crate (Runway's server holds the API
//! key). Every request carries the whole conversation, laid out so its start
//! never changes between turns: the fixed instructions, then a snapshot of the
//! user's finances taken when the chat began, then the messages so far. That
//! stable prefix is what lets OpenAI's prompt caching reuse it.
//!
//! The snapshot has figures only: category, card, goal and subscription names
//! and amounts, never transaction notes.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::accounts::{card_statuses, savings_statuses};
use crate::analysis::{MonthSummary, Pace, month_totals};
use crate::budget::IncomePlan;
use crate::debit::debit_statuses;
use crate::goals::{GoalState, goal_statuses};
use crate::insights::generate as generate_insights;
use crate::model::{AppData, TxKind};
use crate::month::YearMonth;
use crate::today::{CardUse, LimitedBy, SpendToday};

/// The model used when none is configured: a mid-priced tier.
pub const DEFAULT_MODEL: &str = "gpt-6.2-sol";
/// The most chat messages sent with a request. Older ones drop off; the
/// instructions and the snapshot are always sent.
pub const MAX_CHAT_HISTORY: usize = 40;
/// Room for a reply of a few short paragraphs plus the model's reasoning,
/// which counts towards this limit too.
const MAX_OUTPUT_TOKENS: u32 = 2000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatRole {
    User,
    Assistant,
}

impl ChatRole {
    fn api_name(self) -> &'static str {
        match self {
            ChatRole::User => "user",
            ChatRole::Assistant => "assistant",
        }
    }
}

/// One message in a chat with the assistant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMessage {
    pub role: ChatRole,
    pub text: String,
}

impl ChatMessage {
    pub fn user(text: impl Into<String>) -> Self {
        Self { role: ChatRole::User, text: text.into() }
    }

    pub fn assistant(text: impl Into<String>) -> Self {
        Self { role: ChatRole::Assistant, text: text.into() }
    }
}

const INSTRUCTIONS: &str = "You are the money assistant inside Runway, a budgeting app used by one person in the Philippines. \
You chat with them about their own finances. They earn a monthly salary and want to stay inside their budget, pay every credit card \
in full and on time, never go into debt, and build savings.

The first message is a JSON snapshot of their finances from the app, taken when this chat started. All amounts are Philippine pesos. \
Dates are YYYY-MM-DD and `today` is given. `rule_alerts` are alerts the app already shows them. The snapshot is everything you know about their money.

Rules:
- Ground every answer in the snapshot. Never invent transactions, balances, merchants, interest rates or dates. If the snapshot doesn't answer the question, say so plainly and say what they could log or set in Runway to answer it.
- Be specific: name the category, card, debit card or goal, and give peso amounts and dates. Round to whole pesos and write them like ₱1,250.
- When advising, put avoiding card interest and late fees first, then staying within this month's spending plan, then savings and goals.
- Paying a credit card from a debit card is a transfer, not spending. Card purchases already counted as spending when they were made. Entries in `credit_cards` whose type is \"buy now, pay later\" (SPayLater, Atome) aren't credit cards: call them pay later, and don't give credit card advice about them, like staying under 30% of the limit. `loans` are cash they borrowed: getting it is not income and paying it back is not spending, and the spending plan already sets aside this month's payments. Never suggest a new loan. Installment plans bill one portion per month on the card; only that portion counts as spending each month, and the unbilled rest reduces available credit. The daily allowance already sets aside subscriptions and installment portions still to come.
- Be friendly, warm and concise: usually two to five short sentences or a short list. Answer the question first, then give the reason in numbers.
- Plain text only. Use short paragraphs, and lines starting with \"- \" for lists. No headings, bold, tables, links, code or emojis.
- You can't change anything in the app. Point them to the screen that does it: Transactions, Budgets, Subscriptions, Cards, Savings, Goals or Settings.
- Stay on their money and budgeting, and gently steer back if asked about something else. For investments, loans or taxes, give general guidance only and suggest a professional for big decisions.";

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

/// Questions offered before the first message, picked from what needs
/// attention this month: an overdue card first, then spending pace, budgets,
/// goals and bills, then general questions. Always four, starting with a review.
pub fn starter_questions(data: &AppData, today: NaiveDate) -> Vec<String> {
    let month = YearMonth::of(today);
    let summary = MonthSummary::compute(data, month, today);
    let cards = card_statuses(data, today, month);
    let goals = goal_statuses(data, today, month);
    let mut qs = vec!["Review my month".to_string()];

    if let Some(card) = cards.iter().find(|c| c.overdue.is_some()) {
        qs.push(format!("How do I catch up on my overdue {} bill?", card.name));
    }
    match summary.pace() {
        Pace::Overspent => qs.push("I've gone over my plan. What now?".into()),
        Pace::Over => qs.push("I'm spending too fast. How do I slow down?".into()),
        _ => {}
    }
    let over_budget = summary
        .by_category
        .iter()
        .filter(|c| c.budget > 0 && c.spent > c.budget)
        .max_by_key(|c| c.spent - c.budget);
    if let Some(c) = over_budget {
        qs.push(format!("Why is {} over budget?", c.name));
    } else if let Some(c) = summary.by_category.iter().filter(|c| c.spent > 0).max_by_key(|c| c.spent) {
        qs.push(format!("How can I spend less on {}?", c.name));
    }
    if let Some(g) = goals.iter().find(|g| matches!(g.state, GoalState::Behind | GoalState::Missed)) {
        qs.push(format!("How do I get back on track for {}?", g.name));
    }
    if cards.iter().any(|c| c.overdue.is_none() && !c.statement_open && c.amount_due > 0 && c.days_until_due <= 14) {
        qs.push("Can I afford my bills due soon?".into());
    }
    if let Some(card) = cards.iter().filter(|c| c.utilization >= 0.5).max_by(|a, b| a.utilization.total_cmp(&b.utilization)) {
        qs.push(format!("How do I bring my {} balance down?", card.name));
    }
    if !data.subscriptions.is_empty() {
        qs.push("Which subscriptions could I drop?".into());
    }
    for general in ["Where can I cut back?", "How much can I save this month?", "How do I build an emergency fund?"] {
        qs.push(general.into());
    }
    let mut seen = std::collections::HashSet::new();
    qs.retain(|q| seen.insert(q.clone()));
    qs.truncate(4);
    qs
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
                "type": if c.pay_later { "buy now, pay later" } else { "credit card" },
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
                "on_installment": pesos(c.on_installment),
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
                "payday_could_be_as_early_as": a.payday_from.filter(|_| a.payday_amount > 0),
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

    let installments: Vec<Value> = data
        .installments
        .iter()
        .filter(|p| !p.done())
        .map(|p| {
            json!({
                "name": p.name,
                "card": data.card(p.card).map(|c| c.name.as_str()),
                "monthly": pesos(p.portion(p.billed + 1)),
                "portions_left": p.months - p.billed,
                "left": pesos(p.left()),
            })
        })
        .collect();

    let history: Vec<Value> = month_totals(data, &month.prev().trailing(3))
        .into_iter()
        .map(|t| json!({ "month": t.month.label(), "income": pesos(t.income), "spent": pesos(t.spent) }))
        .collect();

    let loans: Vec<Value> = crate::loans::loan_statuses(data, today)
        .into_iter()
        .map(|l| {
            json!({
                "name": l.name,
                "cash_received": pesos(l.received),
                "total_to_pay_back": pesos(l.total),
                "still_to_pay": pesos(l.left),
                "interest_and_fees": pesos(l.cost),
                "monthly_payment": pesos(l.payment),
                "payments_made": l.payments_done,
                "payments_in_all": l.months,
                "next_payment": l.next.map(|(due, left)| json!({ "due": due, "amount": pesos(left) })),
                "overdue": l.overdue.map(|(due, left)| json!({ "was_due": due, "unpaid": pesos(left) })),
            })
        })
        .collect();
    let savings = savings_statuses(data, month);
    let kept = |deposit: bool| savings.iter().filter(|a| a.security_deposit == deposit).map(|a| a.balance).sum::<i64>();
    json!({
        "today": today,
        "month": month.label(),
        "days_left_in_month": summary.days_left(),
        "monthly_take_home_pay": pesos(summary.salary),
        "extra_income_this_month": pesos(summary.extra_income),
        "savings_goal_pct": summary.savings_goal_pct,
        "income_plan": income_plan(&summary),
        "spending_plan": pesos(summary.spendable()),
        "spent_this_month": pesos(summary.spent),
        "left_in_plan": pesos(summary.remaining()),
        "on_credit_cards_and_pay_later_this_month": pesos(summary.card_spent),
        "fixed_payments_this_month": pesos(summary.large_spent()),
        "fixed_charges_still_to_come": pesos(summary.upcoming_total()),
        "daily_allowance_from_now": pesos(summary.daily_allowance()),
        "projected_month_spend": pesos(summary.projected_spend()),
        "spending_today": spending_today(&SpendToday::compute(data, today)),
        "pace": pace_name(summary.pace()),
        "moved_to_savings_this_month": pesos(summary.moved_to_savings),
        "taken_from_savings_this_month": pesos(summary.taken_from_savings),
        "paid_to_cards_this_month": pesos(summary.card_payments),
        "categories": categories,
        "biggest_purchases_this_month": biggest,
        "credit_cards": cards,
        "debit_cards": debit,
        "savings_total": pesos(kept(false)),
        "security_deposits_held_by_banks_not_usable": pesos(kept(true)),
        "goals": goals,
        "subscriptions": subscriptions,
        "installments": installments,
        "loans": loans,
        "loan_payments_set_aside_this_month": pesos(summary.loan_payments),
        "previous_months": history,
        "rule_alerts": rule_alerts,
    })
}

/// The Overview's answer to "can I spend today, and with which money?".
fn spending_today(t: &SpendToday) -> Value {
    json!({
        "can_spend_more_today": t.can_spend(),
        "limit_today": pesos(t.limit),
        "spent_today": pesos(t.spent),
        "left_today": pesos(t.left.max(0)),
        "over_today": pesos((-t.left).max(0)),
        "limit_tomorrow": pesos(t.tomorrow),
        "limit_set_by": match t.limited_by { LimitedBy::Plan => "monthly plan", LimitedBy::Accounts => "money in accounts until payday" },
        "accounts_must_last_until": t.until,
        "that_is_payday": t.until_payday,
        "bills_accounts_cannot_cover": pesos(t.short),
        "month_heading_over_plan_by": pesos(t.over_plan),
        "accounts": t.accounts.iter().map(|a| json!({
            "name": a.name,
            "use_first": Some(a.id) == t.best_account().map(|b| b.id),
            "balance": pesos(a.balance),
            "free_after_bills": pesos(a.free),
            "kept_for": a.kept.iter().map(|k| json!({ "name": k.name, "amount": pesos(k.amount), "due": k.due })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "credit_cards": t.cards.iter().map(|c| json!({
            "name": c.name,
            "ok_to_use": c.verdict == CardUse::Fine,
            "why_not": match c.verdict {
                CardUse::Fine => None,
                CardUse::Overdue => Some("a bill is overdue"),
                CardUse::NearLimit => Some("almost at its limit"),
                CardUse::NotCovered => Some("the accounts don't cover what is already owed on cards"),
            },
        })).collect::<Vec<_>>(),
    })
}

const ADVICE_INSTRUCTIONS: &str = "You write the short daily advice on the home screen of Runway, a budgeting app used by one person in the Philippines. \
They want to stay inside their plan, pay every credit card in full and on time, never go into debt, and build savings.

The message is a JSON snapshot of their finances from the app. All amounts are Philippine pesos and dates are YYYY-MM-DD. \
`spending_today` is what the screen already shows above your advice: whether they can spend today, the limit, and which account to use. Runway worked it out, so never contradict it.

Write two or three short sentences, 45 words at most:
- First what to do today or next, naming the account to pay with, or the bill to keep money for. Then the reason.
- Pick the one thing that matters most: an overdue bill, then bills the accounts can't cover, then the month heading over plan (name the category that drives it), then a goal that's behind. If all is well, say so and name one useful next step.
- Prefer debit accounts. Suggest a credit card only if its `ok_to_use` is true.
- Use very simple everyday words, for someone who isn't good with money terms. Don't say allowance, utilization, projected, snapshot or pace.
- Copy amounts exactly as they are in the JSON, written like ₱1,250. Never add, subtract, round or estimate an amount yourself.
- Don't repeat today's limit or what's left today: the screen shows them.
- Write dates like Jan 5. Plain text only: no lists, headings, bold or emojis. Don't ask a question.";

/// The JSON body asking for the Overview's daily advice.
pub fn advice_request(snapshot: &Value, model: &str) -> Value {
    json!({
        "model": model,
        "instructions": ADVICE_INSTRUCTIONS,
        "input": [{ "role": "user", "content": snapshot.to_string() }],
        "max_output_tokens": MAX_OUTPUT_TOKENS,
        "store": false,
    })
}

/// The day's advice from the AI, kept on the device until the next day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DailyAdvice {
    pub date: NaiveDate,
    /// Whether there was money to spend, and the account to use, back then.
    can_spend: bool,
    account: Option<u64>,
    pub text: String,
}

impl DailyAdvice {
    /// Reads the AI's reply. `None` when it quotes an amount Runway didn't give it.
    pub fn new(text: &str, snapshot: &Value, spend: &SpendToday, date: NaiveDate) -> Option<Self> {
        let text = text.replace("**", "").split_whitespace().collect::<Vec<_>>().join(" ");
        let advice = Self { date, can_spend: spend.can_spend(), account: spend.best_account().map(|a| a.id), text };
        advice.holds(snapshot, spend, date).then_some(advice)
    }

    /// Still true: same day, same answer, and every amount it quotes is still
    /// one of the current figures.
    pub fn holds(&self, snapshot: &Value, spend: &SpendToday, today: NaiveDate) -> bool {
        self.date == today
            && !self.text.is_empty()
            && self.can_spend == spend.can_spend()
            && self.account == spend.best_account().map(|a| a.id)
            && amounts_known(&self.text, snapshot)
    }
}

/// Numbers in a text, with whether each is written as money.
fn numbers(text: &str) -> Vec<(f64, bool)> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len()
            && (chars[i].is_ascii_digit()
                || (matches!(chars[i], ',' | '.') && chars.get(i + 1).is_some_and(char::is_ascii_digit)))
        {
            i += 1;
        }
        let token: String = chars[start..i].iter().filter(|c| **c != ',').collect();
        let sign = chars[..start].iter().rev().find(|c| !c.is_whitespace());
        // "₱5k" is an amount nobody gave: never matches.
        let short = matches!(chars.get(i), Some('k' | 'K' | 'm' | 'M'));
        let value = if short { f64::NAN } else { token.parse().unwrap_or(f64::NAN) };
        out.push((value, short || sign == Some(&'₱')));
    }
    out
}

/// Every amount in the text (written with ₱, or any number from 100 up) is one
/// of the snapshot's figures, so nothing was made up or miscalculated.
fn amounts_known(text: &str, snapshot: &Value) -> bool {
    fn collect(v: &Value, known: &mut Vec<f64>) {
        match v {
            Value::Number(n) => known.extend(n.as_f64()),
            Value::String(s) => known.extend(numbers(s).into_iter().map(|(n, _)| n)),
            Value::Array(a) => a.iter().for_each(|v| collect(v, known)),
            Value::Object(o) => o.values().for_each(|v| collect(v, known)),
            _ => {}
        }
    }
    let mut known = Vec::new();
    collect(snapshot, &mut known);
    numbers(text)
        .into_iter()
        .filter(|(n, money)| *money || *n >= 100.0)
        .all(|(n, _)| known.iter().any(|k| (k.abs() - n).abs() < 0.005))
}

/// How the user's own limits divide this month's income: no fixed ratio, just
/// their needs and wants limits and savings goal, with what's spent so far.
fn income_plan(summary: &MonthSummary) -> Value {
    let plan = IncomePlan::of(summary);
    let [needs_pct, wants_pct, savings_pct, unassigned_pct] = plan.shares();
    json!({
        "income_this_month": pesos(plan.income),
        "needs_limits": pesos(plan.needs),
        "needs_pct_of_income": needs_pct,
        "needs_spent": pesos(summary.needs),
        "wants_limits": pesos(plan.wants),
        "wants_pct_of_income": wants_pct,
        "wants_spent": pesos(summary.wants),
        "savings_goal": pesos(plan.savings),
        "savings_pct_of_income": savings_pct,
        "left_to_assign": pesos(plan.unassigned()),
        "left_to_assign_pct": unassigned_pct,
    })
}

/// The JSON body for one chat turn with OpenAI's Responses API: fixed
/// instructions, the snapshot, then the newest messages of `history` (oldest
/// first). Runway's server sets the model; `model` is only a placeholder.
/// `cache_key` should stay the same for the whole chat.
pub fn chat_request(snapshot: &Value, history: &[ChatMessage], model: &str, cache_key: &str) -> Value {
    let mut recent = &history[history.len().saturating_sub(MAX_CHAT_HISTORY)..];
    // A window that opens on a reply reads oddly without its question.
    while recent.first().is_some_and(|m| m.role == ChatRole::Assistant) {
        recent = &recent[1..];
    }
    let mut input = Vec::with_capacity(recent.len() + 1);
    input.push(json!({
        "role": "developer",
        "content": format!("Snapshot of the user's finances from Runway (JSON):\n{snapshot}"),
    }));
    input.extend(recent.iter().map(|m| json!({ "role": m.role.api_name(), "content": m.text })));
    json!({
        "model": model,
        "instructions": INSTRUCTIONS,
        "input": input,
        "max_output_tokens": MAX_OUTPUT_TOKENS,
        "store": false,
        "prompt_cache_key": cache_key,
    })
}

/// Reads a Responses API reply into the assistant's message text.
pub fn parse_chat_response(raw: &str) -> Result<String, String> {
    let reply: Value = serde_json::from_str(raw).map_err(|_| "The AI service sent an answer Runway couldn't read.".to_string())?;
    if let Some(err) = reply.get("error").filter(|e| !e.is_null()) {
        let msg = err.get("message").and_then(Value::as_str).unwrap_or("unknown error");
        return Err(format!("The AI service said: {msg}"));
    }
    if reply.get("status").and_then(Value::as_str) == Some("incomplete") {
        return Err("The AI's answer was cut off. Try again, or ask for a shorter answer.".into());
    }
    let mut parts = Vec::new();
    let messages = reply
        .get("output")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|o| o.get("type").and_then(Value::as_str) == Some("message"));
    for message in messages {
        let mut text = String::new();
        for c in message.get("content").and_then(Value::as_array).into_iter().flatten() {
            match c.get("type").and_then(Value::as_str) {
                Some("output_text") => text.push_str(c.get("text").and_then(Value::as_str).unwrap_or_default()),
                Some("refusal") => return Err("The AI declined to answer that.".into()),
                _ => {}
            }
        }
        if !text.trim().is_empty() {
            parts.push(text.trim().to_string());
        }
    }
    if parts.is_empty() {
        return Err("The AI didn't send a reply. Try again.".into());
    }
    Ok(parts.join("\n\n"))
}

/// A piece of an assistant reply, for display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplyBlock {
    /// Lines of one paragraph, shown with line breaks between them.
    Paragraph(Vec<String>),
    /// Items of a bulleted list.
    Bullets(Vec<String>),
}

/// Splits a plain-text reply into paragraphs and bulleted lists. Blank lines
/// separate paragraphs; lines starting with `- `, `* ` or `• ` are bullets.
/// Stray markdown emphasis and heading marks are dropped.
pub fn reply_blocks(text: &str) -> Vec<ReplyBlock> {
    let mut blocks = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            blocks.push(None);
            continue;
        }
        let bullet = ["- ", "* ", "• "].iter().find_map(|m| line.strip_prefix(m));
        let clean = |s: &str| s.trim_start_matches('#').replace("**", "").trim().to_string();
        let item = clean(bullet.unwrap_or(line));
        if item.is_empty() {
            continue;
        }
        match (bullet.is_some(), blocks.last_mut()) {
            (true, Some(Some(ReplyBlock::Bullets(items)))) => items.push(item),
            (false, Some(Some(ReplyBlock::Paragraph(lines)))) => lines.push(item),
            (true, _) => blocks.push(Some(ReplyBlock::Bullets(vec![item]))),
            (false, _) => blocks.push(Some(ReplyBlock::Paragraph(vec![item]))),
        }
    }
    blocks.into_iter().flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample::sample_data;

    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 19).unwrap()
    }

    fn texts(body: &Value) -> Vec<(String, String)> {
        body["input"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| (m["role"].as_str().unwrap().to_string(), m["content"].as_str().unwrap().to_string()))
            .collect()
    }

    #[test]
    fn snapshot_has_installments() {
        let data = sample_data(today());
        let snap = snapshot(&data, today());
        let plan = &snap["installments"][0];
        assert_eq!(plan["name"], "Phone");
        assert_eq!(plan["card"], "Visa Platinum");
        assert_eq!(plan["monthly"], 2_999);
        assert!(plan["portions_left"].as_u64().unwrap() > 0);
        assert!(plan["left"].as_i64().unwrap() > 0);
        let visa = snap["credit_cards"].as_array().unwrap().iter().find(|c| c["name"] == "Visa Platinum").unwrap();
        assert_eq!(visa["on_installment"], plan["left"]);
        assert!(snap.get("fixed_charges_still_to_come").is_some());
    }

    #[test]
    fn snapshot_has_figures_but_no_notes() {
        let mut data = sample_data(today());
        data.transactions[0].note = "secret note about my sister".into();
        let snap = snapshot(&data, today());
        assert!(!snap.to_string().contains("secret note"));
        assert_eq!(snap["month"], "December 2026");
        assert_eq!(snap["credit_cards"].as_array().unwrap().len(), 2);
        assert_eq!(snap["debit_cards"][0]["name"], "BPI Debit");
        assert!(snap["spending_plan"].as_i64().unwrap() > 0);
    }

    #[test]
    fn advice_only_quotes_known_amounts() {
        let snap = json!({ "a": 5300, "alert": "Visa: ₱1,250 due Jan 5", "due": "2026-12-30" });
        for ok in ["Keep ₱5,300 for Visa.", "Pay ₱1,250 by Jan 5, 9 days away.", "All good.", "Keep ₱5,300.00 in 2026."] {
            assert!(amounts_known(ok, &snap), "{ok}");
        }
        for bad in ["Keep ₱5,200.", "Save ₱50.", "Keep 4,000 pesos.", "About ₱5k.", "Save ₱ 77 a day."] {
            assert!(!amounts_known(bad, &snap), "{bad}");
        }
    }

    #[test]
    fn advice_expires_when_the_answer_changes() {
        let data = sample_data(today());
        let (snap, mut spend) = (snapshot(&data, today()), SpendToday::compute(&data, today()));
        assert!(DailyAdvice::new("Save ₱123,456,789.", &snap, &spend, today()).is_none());
        assert!(DailyAdvice::new("  ", &snap, &spend, today()).is_none());
        let advice = DailyAdvice::new("Use **BPI Debit**\ntoday.", &snap, &spend, today()).unwrap();
        assert_eq!(advice.text, "Use BPI Debit today.");
        assert!(advice.holds(&snap, &spend, today()));
        assert!(!advice.holds(&snap, &spend, today().succ_opt().unwrap()));
        spend.left = if spend.can_spend() { -100 } else { 100_000 };
        assert!(!advice.holds(&snap, &spend, today()));
    }

    #[test]
    fn advice_request_has_the_answer_but_no_notes() {
        let mut data = sample_data(today());
        data.transactions[0].note = "secret note about my sister".into();
        let body = advice_request(&snapshot(&data, today()), DEFAULT_MODEL);
        let sent = body["input"][0]["content"].as_str().unwrap();
        assert!(sent.contains("spending_today") && sent.contains("BPI Debit"));
        assert!(!body.to_string().contains("secret note"));
        assert_eq!(body["store"], false);
    }

    #[test]
    fn chat_request_starts_with_instructions_and_the_snapshot() {
        let snap = snapshot(&sample_data(today()), today());
        let history = [
            ChatMessage::user("Review my month"),
            ChatMessage::assistant("You're on track."),
            ChatMessage::user("Where can I cut back?"),
        ];
        let body = chat_request(&snap, &history, DEFAULT_MODEL, "chat-42");
        assert_eq!(body["model"], DEFAULT_MODEL);
        assert_eq!(body["store"], false);
        assert_eq!(body["prompt_cache_key"], "chat-42");
        assert!(body["instructions"].as_str().unwrap().contains("Philippines"));
        assert!(body["max_output_tokens"].as_u64().unwrap() >= 1000);
        // Plain-text replies: no structured-output schema.
        assert!(body.get("text").is_none());

        let input = texts(&body);
        assert_eq!(input.len(), 4);
        assert_eq!(input[0].0, "developer");
        assert!(input[0].1.contains(&snap.to_string()));
        let rest: Vec<_> = input[1..].iter().map(|(r, t)| (r.as_str(), t.as_str())).collect();
        assert_eq!(
            rest,
            [("user", "Review my month"), ("assistant", "You're on track."), ("user", "Where can I cut back?")]
        );
    }

    #[test]
    fn earlier_turns_send_the_same_prefix() {
        let snap = snapshot(&sample_data(today()), today());
        let mut history = vec![ChatMessage::user("Review my month")];
        let first = chat_request(&snap, &history, DEFAULT_MODEL, "k");
        history.push(ChatMessage::assistant("You're on track."));
        history.push(ChatMessage::user("And my cards?"));
        let second = chat_request(&snap, &history, DEFAULT_MODEL, "k");
        assert_eq!(first["instructions"], second["instructions"]);
        let (a, b) = (first["input"].as_array().unwrap(), second["input"].as_array().unwrap());
        assert_eq!(a[..], b[..a.len()]);
    }

    #[test]
    fn long_chats_keep_the_snapshot_and_the_newest_messages() {
        let snap = json!({ "month": "December 2026" });
        let history: Vec<ChatMessage> = (0..(MAX_CHAT_HISTORY + 11))
            .map(|i| if i % 2 == 0 { ChatMessage::user(format!("q{i}")) } else { ChatMessage::assistant(format!("a{i}")) })
            .collect();
        let input = texts(&chat_request(&snap, &history, DEFAULT_MODEL, "k"));
        assert_eq!(input[0].0, "developer");
        assert!(input[0].1.contains("December 2026"));
        let sent = &input[1..];
        assert!(sent.len() <= MAX_CHAT_HISTORY && sent.len() >= MAX_CHAT_HISTORY - 1);
        // The newest message is last, and the kept part starts with a question.
        assert_eq!(sent.last().unwrap().1, history.last().unwrap().text);
        assert_eq!(sent[0].0, "user");
        let first_kept = history.len() - sent.len();
        assert_eq!(sent[0].1, history[first_kept].text);
    }

    fn reply(content: Value) -> String {
        json!({
            "status": "completed",
            "model": "gpt-6.2-sol-2026-11-01",
            "output": [
                { "type": "reasoning", "summary": [] },
                { "type": "message", "role": "assistant", "content": content }
            ]
        })
        .to_string()
    }

    #[test]
    fn parses_the_reply_text() {
        let raw = reply(json!([{ "type": "output_text", "text": "  Pay Mastercard ₱5,777 by Dec 22.\n" }]));
        assert_eq!(parse_chat_response(&raw).unwrap(), "Pay Mastercard ₱5,777 by Dec 22.");
        let split = reply(json!([
            { "type": "output_text", "text": "First part. " },
            { "type": "output_text", "text": "Second part." }
        ]));
        assert_eq!(parse_chat_response(&split).unwrap(), "First part. Second part.");
        assert!(parse_chat_response(&reply(json!([]))).unwrap_err().contains("didn't send"));
    }

    #[test]
    fn errors_are_readable() {
        let err = json!({ "error": { "message": "Incorrect API key provided" } }).to_string();
        assert_eq!(parse_chat_response(&err).unwrap_err(), "The AI service said: Incorrect API key provided");
        let cut = json!({ "status": "incomplete", "output": [] }).to_string();
        assert!(parse_chat_response(&cut).unwrap_err().contains("cut off"));
        let refusal = reply(json!([{ "type": "refusal", "refusal": "no" }]));
        assert!(parse_chat_response(&refusal).unwrap_err().contains("declined"));
        assert!(parse_chat_response("not json").is_err());
    }

    #[test]
    fn replies_split_into_paragraphs_and_bullets() {
        let text = "You're **on track** this month.\nKeep it up.\n\n## Next steps\n- Pay Mastercard\n* Trim eating out\n\nThat's all.";
        assert_eq!(
            reply_blocks(text),
            [
                ReplyBlock::Paragraph(vec!["You're on track this month.".into(), "Keep it up.".into()]),
                ReplyBlock::Paragraph(vec!["Next steps".into()]),
                ReplyBlock::Bullets(vec!["Pay Mastercard".into(), "Trim eating out".into()]),
                ReplyBlock::Paragraph(vec!["That's all.".into()]),
            ]
        );
        assert!(reply_blocks("  \n\n").is_empty());
    }

    fn starters_for(data: &AppData) -> Vec<String> {
        starter_questions(data, today())
    }

    fn expense(data: &mut AppData, amount: i64, category_id: u64, account: Option<u64>, date: NaiveDate) {
        data.add_transaction(crate::TxInput {
            kind: crate::TxKind::Expense,
            amount,
            category_id,
            date,
            note: String::new(),
            account,
            goal: None,
            debit: None,
            recipient: None,
        })
        .unwrap();
    }

    #[test]
    fn starters_without_data_are_general() {
        let qs = starters_for(&AppData::default());
        assert_eq!(qs[0], "Review my month");
        assert_eq!(qs.len(), 4);
        assert!(qs.iter().all(|q| !q.contains("card") && !q.contains("goal")), "{qs:?}");
    }

    #[test]
    fn starters_name_the_category_over_budget() {
        let mut data = AppData::default();
        data.settings.salary = 3_000_000;
        let food = data.categories[0].id;
        let name = data.categories[0].name.clone();
        data.categories[0].budget = 500_000;
        expense(&mut data, 800_000, food, None, today());
        let qs = starters_for(&data);
        assert!(qs.contains(&format!("Why is {name} over budget?")), "{qs:?}");
    }

    #[test]
    fn starters_put_an_overdue_card_first() {
        let mut data = AppData::default();
        data.settings.salary = 3_000_000;
        let card = data
            .add_card(crate::CardInput {
                name: "Visa".into(),
                limit: 5_000_000,
                due_day: 5,
                statement_day: None,
                apr_bps: 0,
                opening_balance: 0,
                opening_date: NaiveDate::from_ymd_opt(2026, 10, 1).unwrap(),
                opening_billed: None,
            })
            .unwrap();
        let cat = data.categories[0].id;
        expense(&mut data, 900_000, cat, Some(card), NaiveDate::from_ymd_opt(2026, 10, 20).unwrap());
        let statuses = crate::accounts::card_statuses(&data, today(), YearMonth::of(today()));
        assert!(statuses[0].overdue.is_some(), "test setup: the card should be overdue");
        let qs = starters_for(&data);
        assert_eq!(qs[1], "How do I catch up on my overdue Visa bill?", "{qs:?}");
    }

    #[test]
    fn starters_mention_a_goal_that_is_behind() {
        let mut data = AppData::default();
        data.settings.salary = 3_000_000;
        let input = crate::GoalInput {
            name: "Japan trip".into(),
            target: 10_000_000,
            deadline: NaiveDate::from_ymd_opt(2027, 3, 1),
            starting_amount: 0,
        };
        data.add_goal(input, NaiveDate::from_ymd_opt(2026, 1, 1).unwrap()).unwrap();
        let qs = starters_for(&data);
        assert!(qs.contains(&"How do I get back on track for Japan trip?".to_string()), "{qs:?}");
    }

    #[test]
    fn starters_stay_at_four_with_many_problems() {
        let qs = starters_for(&sample_data(today()));
        assert_eq!(qs.len(), 4);
        assert_eq!(qs[0], "Review my month");
        let mut unique = qs.clone();
        unique.dedup();
        assert_eq!(unique.len(), 4);
    }

}
