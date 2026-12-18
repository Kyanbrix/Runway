use dioxus::prelude::*;
use finance_core::{
    PESO,
    CategoryKind, MonthSummary, MonthTiming, OTHER_CATEGORY_ID, cents_to_input, parse_amount,
    split_income, suggest_budgets,
};

use crate::components::charts::slot_class;
use crate::components::icons::{Icon, Svg};
use crate::components::widgets::{Meter, Modal, MonthSwitcher};
use crate::store::{ConfirmAction, use_store};

#[component]
pub fn Budgets() -> Element {
    let store = use_store();
    let summary = use_memo(move || {
        MonthSummary::compute(&store.data.read(), (store.month)(), (store.today)())
    });
    let s = summary.read();
    let cur = PESO;
    let mut suggesting = use_signal(|| false);
    let mut editing = use_signal(|| None::<u64>);

    let split = split_income(s.income(), s.savings_goal_pct);
    let categories = store.data.read().categories.clone();
    let total_budget: i64 = categories.iter().map(|c| c.budget).sum();
    let spendable = s.spendable();
    let kept = s.net();
    let savings_ratio = if split.savings > 0 {
        kept.max(0) as f64 / split.savings as f64
    } else {
        0.0
    };
    let is_current = matches!(s.timing, MonthTiming::Current { .. });

    rsx! {
        div { class: "page",
            header { class: "page-head",
                MonthSwitcher {}
                div { class: "head-actions",
                    button { class: "btn primary", onclick: move |_| suggesting.set(true),
                        Svg { icon: Icon::Sparkle, size: 16 } "Suggest budgets"
                    }
                }
            }
            h1 { class: "page-title", "Budgets" }

            section { class: "panel split-panel",
                header { class: "panel-head",
                    div {
                        h2 { class: "panel-title", "50/30/20 split of your income" }
                        p { class: "panel-sub",
                            "Needs get half of take-home pay, your savings goal is set aside first, and wants get the rest."
                        }
                    }
                }
                div { class: "split-rows",
                    SplitRow { label: "Needs", hint: "Rent, groceries, bills, transport, health", spent: s.needs, target: split.needs }
                    SplitRow { label: "Wants", hint: "Eating out, shopping, fun", spent: s.wants, target: split.wants }
                    div { class: "split-row",
                        div { class: "split-label",
                            span { class: "split-name", "Savings" }
                            span { class: "split-hint", "{s.savings_goal_pct}% goal" }
                        }
                        div { class: "split-meter",
                            div { class: if savings_ratio >= 1.0 { "meter good" } else { "meter ok" },
                                div { class: "meter-fill", style: "width: {(savings_ratio * 100.0).clamp(0.0, 100.0)}%" }
                            }
                        }
                        div { class: "split-values",
                            span { class: "split-amount", "{cur.format_whole(kept.max(0))}" }
                            span { class: "split-target",
                                if is_current { "kept so far of {cur.format_whole(split.savings)}" } else { "kept of {cur.format_whole(split.savings)}" }
                            }
                        }
                    }
                }
            }

            section { class: "panel",
                header { class: "panel-head",
                    div {
                        h2 { class: "panel-title", "Category budgets" }
                        p { class: "panel-sub",
                            "Limits total {cur.format_whole(total_budget)} of the {cur.format_whole(spendable)} you can spend after saving."
                        }
                    }
                }
                if total_budget > spendable && spendable > 0 {
                    p { class: "inline-alert warning", role: "alert",
                        Svg { icon: Icon::Alert, size: 16 }
                        "Your limits add up to {cur.format_whole(total_budget - spendable)} more than you can spend. Suggested budgets will rebalance them."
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

        if suggesting() {
            SuggestDialog { on_close: move |_| suggesting.set(false) }
        }
        if let Some(id) = editing() {
            CategoryDialog { key: "{id}", id, on_close: move |_| editing.set(None) }
        }
    }
}

#[component]
fn SplitRow(label: String, hint: String, spent: i64, target: i64) -> Element {
    let cur = PESO;
    let ratio = if target > 0 {
        spent as f64 / target as f64
    } else if spent > 0 {
        2.0
    } else {
        0.0
    };
    let status = if ratio > 1.0 {
        format!("{} over", cur.format_whole(spent - target))
    } else {
        format!("of {}", cur.format_whole(target))
    };
    rsx! {
        div { class: "split-row",
            div { class: "split-label",
                span { class: "split-name", "{label}" }
                span { class: "split-hint", "{hint}" }
            }
            div { class: "split-meter", Meter { ratio } }
            div { class: "split-values",
                span { class: "split-amount", "{cur.format_whole(spent)}" }
                span { class: if ratio > 1.0 { "split-target over" } else { "split-target" }, "{status}" }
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
    // Keep the field in sync when budgets change elsewhere (e.g. suggestions).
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
                        store.notify(format!("Added {}.", name().trim()), None);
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
fn SuggestDialog(on_close: EventHandler<()>) -> Element {
    let store = use_store();
    let cur = PESO;
    let data = store.data.read();
    let suggestions = suggest_budgets(&data, (store.month)());
    let split = split_income(data.settings.salary, data.settings.savings_goal_pct);
    let rows: Vec<(u64, String, i64, i64)> = suggestions
        .iter()
        .filter_map(|(id, amount)| {
            data.category(*id)
                .map(|c| (*id, c.name.clone(), c.budget, *amount))
        })
        .collect();
    let no_salary = data.settings.salary <= 0;
    drop(data);
    let apply = suggestions.clone();
    rsx! {
        Modal { title: "Suggested budgets", on_close: move |_| on_close.call(()), wide: true,
            if no_salary {
                p { class: "dialog-text", "Add your monthly take-home pay in Settings first. Suggestions are a share of it." }
            } else {
                p { class: "dialog-text",
                    "From your pay: {cur.format_whole(split.needs)} for needs, {cur.format_whole(split.wants)} for wants and {cur.format_whole(split.savings)} saved. Each category's share leans on what you actually spent over the last three months."
                }
                table { class: "data-table",
                    thead { tr { th { "Category" } th { class: "num", "Current" } th { class: "num", "Suggested" } } }
                    tbody {
                        {rows.iter().map(|(id, name, current, suggested)| {
                            let current = if *current > 0 { cur.format_whole(*current) } else { "None".into() };
                            rsx! { tr { key: "{id}", td { "{name}" } td { class: "num", "{current}" } td { class: "num strong", "{cur.format_whole(*suggested)}" } } }
                        })}
                    }
                }
            }
            div { class: "dialog-actions",
                button { class: "btn ghost", onclick: move |_| on_close.call(()), "Cancel" }
                button {
                    class: "btn primary",
                    disabled: no_salary,
                    onclick: move |_| {
                        let apply = apply.clone();
                        store.update(move |d| {
                            for (id, amount) in apply {
                                if let Some(c) = d.categories.iter_mut().find(|c| c.id == id) {
                                    c.budget = amount;
                                }
                            }
                        });
                        store.notify("Suggested budgets applied.", None);
                        on_close.call(());
                    },
                    "Apply suggestions"
                }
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
                            store.notify("Category saved.", None);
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
