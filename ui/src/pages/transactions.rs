use std::collections::BTreeMap;

use chrono::NaiveDate;
use dioxus::prelude::*;
use finance_core::{PESO, Transaction, TxKind};

use crate::components::charts::slot_class;
use crate::components::icons::{Icon, Svg};
use crate::components::widgets::MonthSwitcher;
use crate::store::{Editor, use_store};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KindFilter {
    All,
    Expenses,
    Income,
    Transfers,
}

#[component]
pub fn Transactions() -> Element {
    let store = use_store();
    let mut editor = store.editor;
    let mut category_filter = store.category_filter;
    let mut account_filter = store.account_filter;
    let mut kind_filter = use_signal(|| KindFilter::All);
    let mut query = use_signal(String::new);
    let cur = PESO;
    let month = (store.month)();

    let data = store.data.read();
    let filter_name = account_filter()
        .and_then(|id| finance_core::wallet::wallet(&data).into_iter().find(|e| e.id == id))
        .map(|e| e.name);
    let q = query().trim().to_lowercase();
    let mut rows: Vec<Transaction> = data
        .transactions
        .iter()
        .filter(|t| month.contains(t.date))
        .filter(|t| match kind_filter() {
            KindFilter::All => true,
            KindFilter::Expenses => t.kind == TxKind::Expense,
            KindFilter::Income => t.kind == TxKind::Income,
            KindFilter::Transfers => t.kind.is_transfer(),
        })
        .filter(|t| {
            category_filter().is_none_or(|c| t.kind == TxKind::Expense && t.category_id == c)
        })
        .filter(|t| {
            account_filter().is_none_or(|a| t.account == Some(a) || t.debit == Some(a))
        })
        .filter(|t| {
            q.is_empty()
                || t.note.to_lowercase().contains(&q)
                || data
                    .category(t.category_id)
                    .is_some_and(|c| t.kind == TxKind::Expense && c.name.to_lowercase().contains(&q))
                || t.account.and_then(|a| account_name(&data, a)).is_some_and(|n| n.to_lowercase().contains(&q))
                || t.debit.and_then(|a| data.debit_account(a)).is_some_and(|a| a.name.to_lowercase().contains(&q))
        })
        .cloned()
        .collect();
    rows.sort_by(|a, b| b.date.cmp(&a.date).then(b.id.cmp(&a.id)));

    let mut by_day: BTreeMap<NaiveDate, Vec<Transaction>> = BTreeMap::new();
    for t in rows.iter() {
        by_day.entry(t.date).or_default().push(t.clone());
    }
    let spent: i64 = rows
        .iter()
        .filter(|t| t.kind == TxKind::Expense)
        .map(|t| t.amount)
        .sum();
    let received: i64 = rows
        .iter()
        .filter(|t| t.kind == TxKind::Income)
        .map(|t| t.amount)
        .sum();
    let categories = data.categories.clone();
    let filtered =
        category_filter().is_some() || account_filter().is_some() || kind_filter() != KindFilter::All || !q.is_empty();
    let count = rows.len();
    let count_label = if count == 1 {
        "1 entry".to_string()
    } else {
        format!("{count} entries")
    };
    drop(data);

    rsx! {
        div { class: "page",
            header { class: "page-head",
                MonthSwitcher {}
                div { class: "head-actions",
                    button { class: "btn ghost", onclick: move |_| editor.set(Some(Editor::New(TxKind::Income))),
                        Svg { icon: Icon::Plus, size: 16 } "Add income"
                    }
                    button { class: "btn primary", onclick: move |_| editor.set(Some(Editor::New(TxKind::Expense))),
                        Svg { icon: Icon::Plus, size: 16 } "Add expense"
                    }
                }
            }
            h1 { class: "page-title", "Transactions" }

            div { class: "filters", role: "search",
                label { class: "search",
                    Svg { icon: Icon::Search, size: 16 }
                    input {
                        r#type: "search",
                        placeholder: "Search notes, categories or cards",
                        "aria-label": "Search transactions",
                        value: "{query}",
                        oninput: move |e| query.set(e.value()),
                    }
                }
                div { class: "segmented small", role: "radiogroup", "aria-label": "Show",
                    {[(KindFilter::All, "All"), (KindFilter::Expenses, "Expenses"), (KindFilter::Income, "Income"), (KindFilter::Transfers, "Transfers")].into_iter().map(|(k, label)| rsx! {
                        button {
                            key: "{label}",
                            role: "radio",
                            "aria-checked": "{kind_filter() == k}",
                            class: if kind_filter() == k { "seg-opt on" } else { "seg-opt" },
                            onclick: move |_| kind_filter.set(k),
                            "{label}"
                        }
                    })}
                }
                select {
                    "aria-label": "Category",
                    value: category_filter().map(|c| c.to_string()).unwrap_or_default(),
                    onchange: move |e| category_filter.set(e.value().parse().ok()),
                    option { value: "", "All categories" }
                    {categories.iter().map(|c| rsx! { option { key: "{c.id}", value: "{c.id}", "{c.name}" } })}
                }
                if let Some(name) = filter_name {
                    button {
                        class: "chip on filter-chip",
                        "aria-label": "Stop showing only {name}",
                        onclick: move |_| account_filter.set(None),
                        "{name}"
                        Svg { icon: Icon::Close, size: 14 }
                    }
                }
                if filtered {
                    button {
                        class: "btn link",
                        onclick: move |_| {
                            account_filter.set(None);
                            category_filter.set(None);
                            kind_filter.set(KindFilter::All);
                            query.set(String::new());
                        },
                        "Clear filters"
                    }
                }
            }

            p { class: "list-summary",
                "{count_label}"
                if spent > 0 { span { "Spent {cur.format(spent)}" } }
                if received > 0 { span { "Received {cur.format(received)}" } }
            }

            if rows.is_empty() {
                div { class: "panel empty",
                    if filtered {
                        p { "No transactions match these filters." }
                    } else {
                        p { "No transactions in {month.label()} yet." }
                        button { class: "btn primary", onclick: move |_| editor.set(Some(Editor::New(TxKind::Expense))), "Add expense" }
                    }
                }
            } else {
                div { class: "day-groups",
                    {by_day.into_iter().rev().map(|(day, txs)| {
                        let day_spent: i64 = txs.iter().filter(|t| t.kind == TxKind::Expense).map(|t| t.amount).sum();
                        let heading = day.format("%A, %B %-d").to_string();
                        rsx! {
                            section { key: "{day}", class: "panel day-group",
                                header { class: "day-head",
                                    h2 { "{heading}" }
                                    if day_spent > 0 { span { "{cur.format(day_spent)} spent" } }
                                }
                                ul { class: "tx-list",
                                    {txs.into_iter().map(|t| rsx! { TxRow { key: "{t.id}", tx: t.clone() } })}
                                }
                            }
                        }
                    })}
                }
            }
        }
    }
}

/// One transaction. Clicking it opens the editor.
#[component]
pub fn TxRow(tx: Transaction, #[props(default)] show_date: bool) -> Element {
    let store = use_store();
    let mut editor = store.editor;
    let cur = PESO;
    let data = store.data.read();
    let account = tx.account.and_then(|a| account_name(&data, a));
    let goal = tx.goal.and_then(|g| data.goal(g)).map(|g| g.name.clone());
    let debit = tx.debit.and_then(|a| data.debit_account(a)).map(|a| a.name.clone());
    let (name, slot) = match tx.kind {
        TxKind::Expense => data
            .category(tx.category_id)
            .map(|c| (c.name.clone(), c.color_slot))
            .unwrap_or(("Other".into(), None)),
        TxKind::Income => ("Income".to_string(), None),
        TxKind::CardPayment => (format!("Paid {}", account.clone().unwrap_or_default()), None),
        TxKind::SavingsDeposit => (format!("To {}", account.clone().unwrap_or_default()), None),
        TxKind::SavingsWithdrawal => (format!("From {}", account.clone().unwrap_or_default()), None),
    };
    drop(data);
    let income = tx.kind == TxKind::Income;
    let transfer = tx.kind.is_transfer();
    let amount = if income {
        format!("+{}", cur.format(tx.amount))
    } else {
        cur.format(tx.amount)
    };
    let swatch = if income {
        "swatch income".to_string()
    } else if transfer {
        "swatch transfer".to_string()
    } else {
        format!("swatch {}", slot_class(slot))
    };
    let title = if !tx.note.is_empty() {
        tx.note.clone()
    } else if transfer {
        tx.kind.label().to_string()
    } else {
        name.clone()
    };
    let mut meta = name.clone();
    if tx.subscription.is_some() {
        meta = format!("{meta}, subscription");
    }
    if tx.kind == TxKind::Expense
        && let Some(card) = &account
    {
        meta = format!("{meta}, on {card}");
    }
    if let Some(debit) = &debit {
        meta = match tx.kind {
            TxKind::Income | TxKind::SavingsWithdrawal => format!("{meta}, into {debit}"),
            _ => format!("{meta}, from {debit}"),
        };
    }
    if let Some(goal) = goal {
        meta = format!("{meta}, for {goal}");
    }
    if show_date {
        meta = format!("{meta}, {}", tx.date.format("%b %-d"));
    }
    let amount_class = if income {
        "tx-amount income"
    } else if transfer {
        "tx-amount transfer"
    } else {
        "tx-amount"
    };
    let id = tx.id;
    rsx! {
        li {
            button {
                class: "tx-row",
                "aria-label": "Edit {title}, {amount}",
                onclick: move |_| editor.set(Some(Editor::Edit(id))),
                span { class: "{swatch}" }
                span { class: "tx-main",
                    span { class: "tx-title", "{title}" }
                    span { class: "tx-meta", "{meta}" }
                }
                span { class: "{amount_class}", "{amount}" }
                span { class: "tx-edit", Svg { icon: Icon::Pencil, size: 16 } }
            }
        }
    }
}

fn account_name(data: &finance_core::AppData, id: u64) -> Option<String> {
    data.card(id)
        .map(|c| c.name.clone())
        .or_else(|| data.savings_account(id).map(|a| a.name.clone()))
}
