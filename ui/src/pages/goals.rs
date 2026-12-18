//! Things to save up for: progress, the monthly amount each needs, and whether
//! the savings goal in Settings is big enough to cover them all.

use chrono::NaiveDate;
use dioxus::prelude::*;
use finance_core::{
    PESO,
    GoalInput, GoalState, GoalStatus, TxKind, YearMonth, cents_to_input, goal_statuses,
    monthly_need, parse_amount,
};

use super::accounts::format_date;
use crate::components::icons::{Icon, Svg};
use crate::components::widgets::Modal;
use crate::store::{ConfirmAction, Editor, Page, use_store};

#[component]
pub fn Goals() -> Element {
    let store = use_store();
    let mut dialog = use_signal(|| None::<Option<u64>>);
    let today = (store.today)();
    let data = store.data.read();
    let goals = goal_statuses(&data, today, YearMonth::of(today));
    let salary = data.settings.salary;
    let pct = data.settings.savings_goal_pct;
    let has_savings = !data.savings.is_empty();
    drop(data);
    let cur = PESO;
    let need = monthly_need(&goals);
    let set_aside = salary * pct as i64 / 100;
    let (active, done): (Vec<GoalStatus>, Vec<GoalStatus>) =
        goals.into_iter().partition(|g| g.state != GoalState::Reached);

    rsx! {
        div { class: "page",
            header { class: "page-head",
                h1 { class: "page-title", "Goals" }
                div { class: "head-actions",
                    button { class: "btn primary", onclick: move |_| dialog.set(Some(None)),
                        Svg { icon: Icon::Plus, size: 16 } "New goal"
                    }
                }
            }

            if active.is_empty() && done.is_empty() {
                section { class: "panel",
                    div { class: "empty",
                        Svg { icon: Icon::Flag, size: 28 }
                        h2 { class: "panel-title", "What are you saving for?" }
                        p {
                            "An emergency fund, a trip, a new phone. Give it a price and a date and Runway works out how much to put aside each month."
                        }
                        button { class: "btn primary", onclick: move |_| dialog.set(Some(None)), "Create a goal" }
                    }
                }
            } else {
                section { class: "panel goal-budget",
                    div { class: "goal-budget-text",
                        h2 { class: "panel-title", "Your goals need {cur.format_whole(need)} a month" }
                        p { class: "panel-sub",
                            if salary == 0 {
                                "Add your take-home pay in Settings to check this against your savings goal."
                            } else if need > set_aside {
                                "That's {cur.format_whole(need - set_aside)} more than your {pct}% savings goal ({cur.format_whole(set_aside)}). Raise the goal or give a goal more time."
                            } else {
                                "Your {pct}% savings goal ({cur.format_whole(set_aside)}) covers it, with {cur.format_whole(set_aside - need)} to spare."
                            }
                        }
                    }
                    if salary > 0 && need > set_aside {
                        button { class: "btn ghost", onclick: move |_| store.go(Page::Settings), "Adjust savings goal" }
                    }
                }
                if !has_savings {
                    p { class: "inline-alert warning",
                        Svg { icon: Icon::Alert, size: 16 }
                        "Add a savings account in Cards & savings to record money put towards your goals."
                        button { class: "btn link", onclick: move |_| store.go(Page::Accounts), "Add savings account" }
                    }
                }
                div { class: "goal-grid",
                    for g in active {
                        GoalTile { key: "{g.goal_id}", status: g, can_save: has_savings, on_edit: move |id| dialog.set(Some(Some(id))) }
                    }
                }
                if !done.is_empty() {
                    h2 { class: "section-title", "Reached" }
                    div { class: "goal-grid",
                        for g in done {
                            GoalTile { key: "{g.goal_id}", status: g, can_save: has_savings, on_edit: move |id| dialog.set(Some(Some(id))) }
                        }
                    }
                }
            }
        }

        if let Some(id) = dialog() {
            GoalDialog { id, on_close: move |_| dialog.set(None) }
        }
    }
}

fn state_class(state: GoalState) -> &'static str {
    match state {
        GoalState::Reached => "good",
        GoalState::OnTrack => "ok",
        GoalState::Behind => "warning",
        GoalState::Missed => "critical",
        GoalState::Open => "neutral",
    }
}

#[component]
fn GoalTile(status: GoalStatus, can_save: bool, on_edit: EventHandler<u64>) -> Element {
    let store = use_store();
    let mut editor = store.editor;
    let cur = PESO;
    let g = status;
    let id = g.goal_id;
    let name = g.name.clone();
    let pct = (g.progress * 100.0).min(100.0);
    let state = state_class(g.state);
    let fill = if g.state == GoalState::Reached { "good" } else { "ok" };
    let plan = match (g.state, g.monthly_needed, g.months_left, g.deadline) {
        (GoalState::Reached, _, _, _) => "All saved. Well done.".to_string(),
        (_, Some(m), Some(n), Some(d)) => format!(
            "Save {} a month for {} to reach it by {}.",
            cur.format_whole(m),
            if n == 1 { "1 month".to_string() } else { format!("{n} months") },
            d.format("%B %Y")
        ),
        (GoalState::Missed, _, _, Some(d)) => {
            format!("The date ({}) has passed. Edit the goal to set a new one.", format_date(d))
        }
        _ => format!("{} to go. Add a date to get a monthly amount.", cur.format_whole(g.remaining)),
    };
    let this_month = g.this_month;

    rsx! {
        article { class: "goal-tile",
            header { class: "account-head",
                span { class: "account-icon goal", Svg { icon: Icon::Flag, size: 18 } }
                h3 { "{g.name}" }
                span { class: "tag {state}", "{g.state.label()}" }
                button { class: "icon-btn", "aria-label": "Edit {g.name}", onclick: move |_| on_edit.call(id),
                    Svg { icon: Icon::Pencil, size: 16 }
                }
            }
            div { class: "goal-amounts",
                span { class: "big-figure", "{cur.format_whole(g.saved.max(0))}" }
                span { class: "muted", "of {cur.format_whole(g.target)}" }
                span { class: "goal-pct", "{pct:.0}%" }
            }
            div {
                class: "meter goal-meter {fill}",
                role: "progressbar",
                "aria-valuenow": "{pct:.0}",
                "aria-valuemin": "0",
                "aria-valuemax": "100",
                "aria-label": "{g.name} progress",
                div { class: "meter-fill", style: "width: {pct}%" }
            }
            p { class: "goal-plan", "{plan}" }
            if this_month != 0 {
                p { class: "muted small",
                    if this_month > 0 { "+{cur.format_whole(this_month)} this month" } else { "−{cur.format_whole(-this_month)} this month" }
                }
            }
            div { class: "button-row",
                if g.state != GoalState::Reached {
                    button {
                        class: "btn primary small",
                        disabled: !can_save,
                        title: if can_save { "" } else { "Add a savings account first" },
                        onclick: move |_| editor.set(Some(Editor::Transfer { kind: TxKind::SavingsDeposit, account: None, goal: Some(id) })),
                        "Add money"
                    }
                }
                button {
                    class: "btn ghost small danger-text push-left",
                    onclick: move |_| store.ask(
                        &format!("Delete {name}?"),
                        "The money you saved for it stays in your savings account.",
                        "Delete goal",
                        ConfirmAction::DeleteGoal(id),
                    ),
                    "Delete"
                }
            }
        }
    }
}

#[component]
fn GoalDialog(id: Option<u64>, on_close: EventHandler<()>) -> Element {
    let store = use_store();
    let today = (store.today)();
    let existing = id.and_then(|id| store.data.peek().goal(id).cloned());
    let mut name = use_signal(|| existing.as_ref().map(|g| g.name.clone()).unwrap_or_default());
    let mut target = use_signal(|| existing.as_ref().map(|g| cents_to_input(g.target)).unwrap_or_default());
    let mut start = use_signal(|| {
        existing
            .as_ref()
            .filter(|g| g.starting_amount > 0)
            .map(|g| cents_to_input(g.starting_amount))
            .unwrap_or_default()
    });
    let mut deadline = use_signal(|| {
        existing.as_ref().and_then(|g| g.deadline).map(|d| d.to_string()).unwrap_or_default()
    });
    let mut error = use_signal(|| None::<String>);
    let cur = PESO;
    let min_date = today.succ_opt().unwrap_or(today).to_string();

    // Live preview of the monthly amount while typing.
    let preview = {
        let target = parse_amount(&target()).ok().filter(|v| *v > 0);
        let start = parse_amount(&start()).unwrap_or(0);
        let date = NaiveDate::parse_from_str(&deadline(), "%Y-%m-%d").ok().filter(|d| *d > today);
        match (target, date) {
            (Some(t), Some(d)) => {
                let months = (((d - today).num_days() as f64 / 30.44).ceil() as i64).max(1);
                let rest = (t - start).max(0);
                Some(format!(
                    "That's {} a month for {months} month{}.",
                    cur.format_whole((rest + months - 1) / months),
                    if months == 1 { "" } else { "s" }
                ))
            }
            _ => None,
        }
    };

    let mut submit = move || {
        let target_c = match parse_amount(&target()) {
            Ok(v) if v > 0 => v,
            _ => return error.set(Some("Enter how much the goal costs.".into())),
        };
        let start_c = if start().trim().is_empty() {
            0
        } else {
            match parse_amount(&start()) {
                Ok(v) => v,
                Err(e) => return error.set(Some(e.to_string())),
            }
        };
        let date = if deadline().is_empty() {
            None
        } else {
            match NaiveDate::parse_from_str(&deadline(), "%Y-%m-%d") {
                Ok(d) => Some(d),
                Err(_) => return error.set(Some("Pick a valid date.".into())),
            }
        };
        let input = GoalInput { name: name(), target: target_c, deadline: date, starting_amount: start_c };
        let mut result = Ok(());
        match id {
            Some(id) => store.update(|d| result = d.update_goal(id, input, today)),
            None => store.update(|d| result = d.add_goal(input, today).map(|_| ())),
        }
        match result {
            Ok(()) => {
                on_close.call(());
                store.notify(if id.is_some() { "Goal updated." } else { "Goal created." }, None);
            }
            Err(e) => error.set(Some(e.to_string())),
        }
    };

    rsx! {
        Modal {
            title: if id.is_some() { "Edit goal".to_string() } else { "New goal".to_string() },
            on_close: move |_| on_close.call(()),
            form {
                class: "tx-form",
                onsubmit: move |e| {
                    e.prevent_default();
                    submit();
                },
                label { class: "field",
                    span { class: "field-label", "What are you saving for?" }
                    input {
                        r#type: "text",
                        placeholder: "e.g. Emergency fund, Japan trip",
                        maxlength: "40",
                        value: "{name}",
                        onmounted: move |e| async move { let _ = e.set_focus(true).await; },
                        oninput: move |e| { name.set(e.value()); error.set(None); },
                    }
                }
                div { class: "field-row",
                    label { class: "field grow",
                        span { class: "field-label", "Amount needed" }
                        div { class: "amount-input",
                            span { class: "currency-symbol", "{cur.symbol}" }
                            input { r#type: "text", inputmode: "decimal", placeholder: "0", value: "{target}",
                                oninput: move |e| { target.set(e.value()); error.set(None); } }
                        }
                    }
                    label { class: "field grow",
                        span { class: "field-label", "Already saved" }
                        div { class: "amount-input",
                            span { class: "currency-symbol", "{cur.symbol}" }
                            input { r#type: "text", inputmode: "decimal", placeholder: "0", value: "{start}",
                                oninput: move |e| { start.set(e.value()); error.set(None); } }
                        }
                    }
                }
                label { class: "field",
                    span { class: "field-label", "Reach it by (optional)" }
                    input { r#type: "date", min: "{min_date}", value: "{deadline}",
                        oninput: move |e| { deadline.set(e.value()); error.set(None); } }
                    if let Some(p) = preview {
                        span { class: "field-hint", "{p}" }
                    } else {
                        span { class: "field-hint", "A good emergency fund is 3 to 6 months of expenses." }
                    }
                }
                if let Some(msg) = error() {
                    p { class: "form-error", role: "alert", Svg { icon: Icon::Alert, size: 16 } "{msg}" }
                }
                div { class: "dialog-actions",
                    button { r#type: "button", class: "btn ghost", onclick: move |_| on_close.call(()), "Cancel" }
                    button { r#type: "submit", class: "btn primary", if id.is_some() { "Save changes" } else { "Create goal" } }
                }
            }
        }
    }
}
