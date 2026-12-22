use dioxus::prelude::*;
use finance_core::{
    PESO,
    CategoryKind, IncomePlan, MonthSummary, MonthTiming, OTHER_CATEGORY_ID, cents_to_input,
    parse_amount,
};

use crate::components::charts::slot_class;
use crate::components::icons::{Icon, Svg};
use crate::components::widgets::{Meter, Modal, MonthHead};
use crate::store::{ConfirmAction, use_store};

#[component]
pub fn Budgets() -> Element {
    let store = use_store();
    let summary = use_memo(move || {
        MonthSummary::compute(&store.data.read(), (store.month)(), (store.today)())
    });
    let s = summary.read();
    let cur = PESO;
    let mut editing = use_signal(|| None::<u64>);

    let categories = store.data.read().categories.clone();
    let total_budget: i64 = categories.iter().map(|c| c.budget).sum();
    let spendable = s.spendable();

    rsx! {
        div { class: "page",
            MonthHead { title: "Budgets" }

            IncomePlanPanel { summary: s.clone() }

            section { class: "panel",
                header { class: "panel-head",
                    div {
                        h2 { class: "panel-title", "Category budgets" }
                        p { class: "panel-sub",
                            "Limits total {cur.format_whole(total_budget)} of the {cur.format_whole(spendable)} you can spend after saving"
                            if s.loan_payments > 0 { " and {cur.format_whole(s.loan_payments)} of loan payments" }
                            "."
                        }
                    }
                }
                if total_budget > spendable && spendable > 0 {
                    p { class: "inline-alert warning", role: "alert",
                        Svg { icon: Icon::Alert, size: 16 }
                        "Your limits add up to {cur.format_whole(total_budget - spendable)} more than you can spend. Lower a few to fit."
                    }
                }
                ul { class: "budget-list",
                    {categories.iter().map(|c| {
                        let spent = s.by_category.iter().find(|x| x.category_id == c.id).map(|x| x.spent).unwrap_or(0);
                        let ratio = if c.budget > 0 { spent as f64 / c.budget as f64 } else { 0.0 };
                        rsx! {
                            BudgetRow {
                                key: "{c.id}",
                                id: c.id,
                                name: c.name.clone(),
                                kind: c.kind,
                                slot: c.color_slot,
                                budget: c.budget,
                                spent,
                                ratio,
                                on_edit: move |id| editing.set(Some(id)),
                            }
                        }
                    })}
                }
                AddCategory {}
            }
        }

        if let Some(id) = editing() {
            CategoryDialog { key: "{id}", id, on_close: move |_| editing.set(None) }
        }
    }
}

/// How the user's own limits and savings goal divide the month's income:
/// one bar for the whole income, then a row per part with what's spent so far.
#[component]
fn IncomePlanPanel(summary: MonthSummary) -> Element {
    let cur = PESO;
    let s = &summary;
    let plan = IncomePlan::of(s);
    let is_current = matches!(s.timing, MonthTiming::Current { .. });
    let is_past = matches!(s.timing, MonthTiming::Past);
    let is_future = matches!(s.timing, MonthTiming::Future);

    let head = rsx! {
        header { class: "panel-head",
            div {
                h2 { class: "panel-title", "Where your income goes" }
                p { class: "panel-sub",
                    if s.savings_goal_pct > 0 {
                        "Your category limits and {s.savings_goal_pct}% savings goal, as shares of this month's income."
                    } else {
                        "Your category limits, as shares of this month's income."
                    }
                }
            }
        }
    };

    if plan.income <= 0 {
        return rsx! {
            section { class: "panel plan-panel",
                {head}
                p { class: "plan-empty",
                    "Your split shows up here once there's income to divide. Set your monthly take-home pay in Settings, or record income for this month."
                }
            }
        };
    }

    let [needs_pct, wants_pct, savings_pct, free_pct] = plan.shares();
    let free = plan.unassigned();
    // Over-planned months scale the bar to the plan and mark where income ends.
    let scale = plan.planned().max(plan.income) as f64;
    let width = |amount: i64| amount.max(0) as f64 / scale * 100.0;
    let income_mark = plan.income as f64 / scale * 100.0;
    let bar_label = if free >= 0 {
        format!(
            "Needs {needs_pct}%, wants {wants_pct}%, savings {savings_pct}%, left to assign {free_pct}% of income"
        )
    } else {
        format!(
            "Needs {needs_pct}%, wants {wants_pct}%, savings {savings_pct}% of income: {} more than income",
            cur.format_whole(-free)
        )
    };
    let income_note = if s.extra_income > 0 {
        format!(
            "{} pay + {} extra",
            cur.format_whole(s.salary),
            cur.format_whole(s.extra_income)
        )
    } else {
        "Take-home pay".to_string()
    };

    let kept = s.net().max(0);
    let savings_ratio = if plan.savings > 0 {
        kept as f64 / plan.savings as f64
    } else {
        0.0
    };
    let savings_status = if plan.savings == 0 {
        "No savings goal set".to_string()
    } else if is_future {
        "Kept at the end of the month".to_string()
    } else if kept >= plan.savings {
        if is_current {
            format!("{} kept so far, goal covered", cur.format_whole(kept))
        } else {
            format!("{} kept, goal reached", cur.format_whole(kept))
        }
    } else if is_current {
        format!("{} kept so far", cur.format_whole(kept))
    } else {
        format!(
            "{} kept, {} short",
            cur.format_whole(kept),
            cur.format_whole(plan.savings - kept)
        )
    };

    rsx! {
        section { class: "panel plan-panel",
            {head}
            div { class: "plan-total",
                span { class: "plan-total-label", "Income" }
                strong { class: "plan-total-amount", "{cur.format_whole(plan.income)}" }
                span { class: "plan-total-note", "{income_note}" }
            }
            div { class: "plan-bar", role: "img", "aria-label": "{bar_label}",
                if plan.needs > 0 { span { class: "plan-seg needs", style: "width: {width(plan.needs)}%" } }
                if plan.wants > 0 { span { class: "plan-seg wants", style: "width: {width(plan.wants)}%" } }
                if plan.savings > 0 { span { class: "plan-seg savings", style: "width: {width(plan.savings)}%" } }
                if free > 0 { span { class: "plan-seg free", style: "width: {width(free)}%" } }
                if free < 0 { span { class: "plan-income-mark", style: "left: {income_mark}%" } }
            }
            if !plan.has_limits() {
                p { class: "plan-empty",
                    "No category limits yet. Set a monthly limit on the categories below and your needs and wants fill in here, as a share of your income."
                }
            }
            ul { class: "plan-rows",
                if plan.has_limits() {
                    PlanRow { kind: "needs", label: "Needs", share: needs_pct, planned: plan.needs, spent: s.needs, is_past }
                    PlanRow { kind: "wants", label: "Wants", share: wants_pct, planned: plan.wants, spent: s.wants, is_past }
                }
                li { class: "plan-row",
                    div { class: "plan-row-head",
                        span { class: "plan-key savings" }
                        span { class: "plan-name", "Savings" }
                        span { class: "plan-share", "{savings_pct}%" }
                        span { class: "plan-amount", "{cur.format_whole(plan.savings)}" }
                    }
                    if plan.savings > 0 && !is_future {
                        div { class: if savings_ratio >= 1.0 { "meter good" } else { "meter ok" },
                            div { class: "meter-fill", style: "width: {(savings_ratio * 100.0).clamp(0.0, 100.0)}%" }
                        }
                    }
                    p { class: "plan-status", "{savings_status}" }
                }
                if free >= 0 {
                    li { class: "plan-row",
                        div { class: "plan-row-head",
                            span { class: "plan-key free" }
                            span { class: "plan-name", "Left to assign" }
                            span { class: "plan-share", "{free_pct}%" }
                            span { class: "plan-amount", "{cur.format_whole(free)}" }
                        }
                        p { class: "plan-status",
                            if free == 0 {
                                "Every peso has a job."
                            } else {
                                "Not in any limit or savings yet. "
                                if s.loan_payments > 0 {
                                    "Loan payments take {cur.format_whole(s.loan_payments)} of it this month."
                                } else {
                                    "Give it to a category below, or keep it as a buffer."
                                }
                            }
                        }
                    }
                } else {
                    li { class: "plan-row over",
                        div { class: "plan-row-head",
                            span { class: "plan-key over", Svg { icon: Icon::Alert, size: 14 } }
                            span { class: "plan-name", "Over-planned" }
                            span { class: "plan-amount", "{cur.format_whole(-free)}" }
                        }
                        p { class: "plan-status",
                            "Your limits and savings goal add up to more than this month's income. Lower a few limits below."
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn PlanRow(
    kind: &'static str,
    label: &'static str,
    share: u32,
    planned: i64,
    spent: i64,
    is_past: bool,
) -> Element {
    let cur = PESO;
    let over = planned > 0 && spent > planned;
    let ratio = if planned > 0 { spent as f64 / planned as f64 } else { 0.0 };
    let status = if planned == 0 {
        format!("No limits set, {} spent", cur.format_whole(spent))
    } else if over {
        format!("{} over, {} spent", cur.format_whole(spent - planned), cur.format_whole(spent))
    } else if is_past {
        format!("{} spent, {} unspent", cur.format_whole(spent), cur.format_whole(planned - spent))
    } else {
        format!("{} spent, {} left", cur.format_whole(spent), cur.format_whole(planned - spent))
    };
    rsx! {
        li { class: "plan-row",
            div { class: "plan-row-head",
                span { class: "plan-key {kind}" }
                span { class: "plan-name", "{label}" }
                span { class: "plan-share", "{share}%" }
                span { class: "plan-amount", "{cur.format_whole(planned)}" }
            }
            if planned > 0 {
                Meter { ratio }
            }
            p { class: if over { "plan-status over" } else { "plan-status" },
                if over { Svg { icon: Icon::Alert, size: 14 } }
                "{status}"
            }
        }
    }
}

#[component]
fn BudgetRow(
    id: u64,
    name: String,
    kind: CategoryKind,
    slot: Option<u8>,
    budget: i64,
    spent: i64,
    ratio: f64,
    on_edit: EventHandler<u64>,
) -> Element {
    let store = use_store();
    let cur = PESO;
    let mut draft = use_signal(|| {
        if budget > 0 {
            cents_to_input(budget)
        } else {
            String::new()
        }
    });
    let mut invalid = use_signal(|| false);
    // Keep the field in sync when budgets change elsewhere (e.g. another device).
    let mut last_budget = use_signal(|| budget);
    if *last_budget.peek() != budget {
        last_budget.set(budget);
        draft.set(if budget > 0 {
            cents_to_input(budget)
        } else {
            String::new()
        });
    }

    let mut commit = move || {
        let text = draft();
        let value = if text.trim().is_empty() {
            Ok(0)
        } else {
            parse_amount(&text)
        };
        match value {
            Ok(v) => {
                invalid.set(false);
                if v != budget {
                    store.update(|d| {
                        if let Some(c) = d.categories.iter_mut().find(|c| c.id == id) {
                            c.budget = v;
                        }
                    });
                }
            }
            Err(_) => invalid.set(true),
        }
    };

    let swatch = slot_class(slot);
    let status = if budget == 0 {
        format!("{} spent, no limit", cur.format_whole(spent))
    } else if spent > budget {
        format!("{} over", cur.format_whole(spent - budget))
    } else {
        format!("{} left", cur.format_whole(budget - spent))
    };
    let status_class = if budget > 0 && spent > budget {
        "budget-status over"
    } else {
        "budget-status"
    };
    let kind_label = kind.label();

    rsx! {
        li { class: "budget-row",
            div { class: "budget-name",
                span { class: "swatch {swatch}" }
                span { class: "name", "{name}" }
                span { class: "tag", "{kind_label}" }
            }
            div { class: "budget-meter",
                if budget > 0 {
                    Meter { ratio }
                } else {
                    div { class: "meter empty" }
                }
                span { class: "{status_class}",
                    if budget > 0 && spent > budget { Svg { icon: Icon::Alert, size: 14 } }
                    "{status}"
                }
            }
            label { class: "budget-input",
                span { class: "sr-only", "Monthly limit for {name}" }
                span { class: "currency-symbol", "{cur.symbol}" }
                input {
                    r#type: "text",
                    inputmode: "decimal",
                    placeholder: "No limit",
                    value: "{draft}",
                    "aria-invalid": "{invalid}",
                    oninput: move |e| draft.set(e.value()),
                    onblur: move |_| commit(),
                    onkeydown: move |e| if e.key() == Key::Enter { commit() },
                }
            }
            button { class: "icon-btn", "aria-label": "Edit {name}", onclick: move |_| on_edit.call(id),
                Svg { icon: Icon::Pencil, size: 16 }
            }
        }
    }
}

#[component]
fn AddCategory() -> Element {
    let store = use_store();
    let mut name = use_signal(String::new);
    let mut kind = use_signal(|| CategoryKind::Want);
    let mut error = use_signal(|| None::<String>);
    rsx! {
        form {
            class: "add-category",
            onsubmit: move |e| {
                e.prevent_default();
                let mut result = Ok(0);
                store.update(|d| result = d.add_category(&name(), kind()));
                match result {
                    Ok(_) => {
                        store.notify(format!("Added {}.", name().trim()));
                        name.set(String::new());
                        error.set(None);
                    }
                    Err(e) => error.set(Some(e.to_string())),
                }
            },
            input {
                r#type: "text",
                placeholder: "New category, e.g. Pets",
                "aria-label": "New category name",
                maxlength: "40",
                value: "{name}",
                oninput: move |e| {
                    name.set(e.value());
                    error.set(None);
                },
            }
            select {
                "aria-label": "Need or want",
                value: if kind() == CategoryKind::Need { "need" } else { "want" },
                onchange: move |e| kind.set(if e.value() == "need" { CategoryKind::Need } else { CategoryKind::Want }),
                option { value: "need", "Need" }
                option { value: "want", "Want" }
            }
            button { r#type: "submit", class: "btn ghost", disabled: name().trim().is_empty(),
                Svg { icon: Icon::Plus, size: 16 } "Add category"
            }
            if let Some(msg) = error() {
                p { class: "form-error", role: "alert", "{msg}" }
            }
        }
    }
}

#[component]
fn CategoryDialog(id: u64, on_close: EventHandler<()>) -> Element {
    let store = use_store();
    let Some(cat) = store.data.peek().category(id).cloned() else {
        return rsx! {};
    };
    let mut name = use_signal(|| cat.name.clone());
    let mut kind = use_signal(|| cat.kind);
    let mut error = use_signal(|| None::<String>);
    let budget = cat.budget;
    let protected = id == OTHER_CATEGORY_ID;
    let title = format!("Edit {}", cat.name);
    let cat_name = cat.name.clone();
    rsx! {
        Modal { title, on_close: move |_| on_close.call(()),
            form {
                class: "tx-form",
                onsubmit: move |e| {
                    e.prevent_default();
                    let mut result = Ok(());
                    store.update(|d| result = d.update_category(id, &name(), kind(), budget));
                    match result {
                        Ok(()) => {
                            store.notify("Category saved.");
                            on_close.call(());
                        }
                        Err(e) => error.set(Some(e.to_string())),
                    }
                },
                label { class: "field",
                    span { class: "field-label", "Name" }
                    input {
                        r#type: "text",
                        maxlength: "40",
                        value: "{name}",
                        onmounted: move |e| async move { let _ = e.set_focus(true).await; },
                        oninput: move |e| name.set(e.value()),
                    }
                }
                fieldset { class: "field",
                    legend { class: "field-label", "Counts as" }
                    div { class: "segmented", role: "radiogroup",
                        button { r#type: "button", role: "radio", "aria-checked": "{kind() == CategoryKind::Need}",
                            class: if kind() == CategoryKind::Need { "seg-opt on" } else { "seg-opt" },
                            onclick: move |_| kind.set(CategoryKind::Need), "Need" }
                        button { r#type: "button", role: "radio", "aria-checked": "{kind() == CategoryKind::Want}",
                            class: if kind() == CategoryKind::Want { "seg-opt on" } else { "seg-opt" },
                            onclick: move |_| kind.set(CategoryKind::Want), "Want" }
                    }
                    p { class: "field-hint", "Needs are costs you can't easily skip. Wants are choices." }
                }
                if let Some(msg) = error() {
                    p { class: "form-error", role: "alert", "{msg}" }
                }
                div { class: "dialog-actions",
                    if !protected {
                        button {
                            r#type: "button",
                            class: "btn ghost danger-text push-left",
                            onclick: move |_| {
                                on_close.call(());
                                store.ask(
                                    &format!("Delete {cat_name}?"),
                                    "Its purchases stay in your history and move to Other.",
                                    "Delete category",
                                    ConfirmAction::DeleteCategory(id),
                                );
                            },
                            Svg { icon: Icon::Trash, size: 16 }
                            "Delete"
                        }
                    }
                    button { r#type: "button", class: "btn ghost", onclick: move |_| on_close.call(()), "Cancel" }
                    button { r#type: "submit", class: "btn primary", "Save category" }
                }
            }
        }
    }
}
