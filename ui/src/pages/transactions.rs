use std::collections::BTreeMap;

use chrono::NaiveDate;
use dioxus::prelude::*;
use finance_core::{PESO, Transaction, TxKind, YearMonth};

use crate::components::charts::slot_class;
use crate::components::icons::{Icon, Svg};
use crate::components::import::ImportDialog;
use crate::components::widgets::{AddButton, MonthDialog, MonthPicker};
use crate::store::{ConfirmAction, Editor, use_store};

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
    let mut account_filter = store.account_filter;
    let mut kind_filter = use_signal(|| KindFilter::All);
    let mut query = use_signal(String::new);
    let mut importing = use_signal(|| false);
    use_effect(move || {
        if !store.shared_images.read().is_empty() {
            importing.set(true);
        }
    });
    let cur = PESO;
    // The month Overview shows. "All months" lasts until leaving the page.
    let mut tx_all = store.tx_all;
    use_drop(move || tx_all.set(false));
    let month = (!tx_all()).then(&*store.month);
    let mut picking_delete = use_signal(|| false);

    let data = store.data.read();
    let filter_name = account_filter()
        .and_then(|id| finance_core::wallet::all_accounts(&data).into_iter().find(|e| e.id == id))
        .map(|e| e.name);
    let q = query().trim().to_lowercase();
    let mut rows: Vec<Transaction> = data
        .transactions
        .iter()
        .filter(|t| month.is_none_or(|m| m.contains(t.date)))
        .filter(|t| match kind_filter() {
            KindFilter::All => true,
            KindFilter::Expenses => t.kind == TxKind::Expense,
            KindFilter::Income => t.kind == TxKind::Income,
            KindFilter::Transfers => t.kind.is_transfer(),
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
                || t.recipient.as_ref().is_some_and(|r| r.to_lowercase().contains(&q))
        })
        .cloned()
        .collect();
    rows.sort_by(|a, b| b.date.cmp(&a.date).then(b.id.cmp(&a.id)));

    let mut by_month: BTreeMap<YearMonth, BTreeMap<NaiveDate, Vec<Transaction>>> = BTreeMap::new();
    for t in rows.iter() {
        by_month.entry(YearMonth::of(t.date)).or_default().entry(t.date).or_default().push(t.clone());
    }
    let months: Vec<YearMonth> = by_month.keys().copied().collect();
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
    let filtered = account_filter().is_some() || kind_filter() != KindFilter::All || !q.is_empty();
    let count = rows.len();
    let count_label = if count == 1 {
        "1 entry".to_string()
    } else {
        format!("{count} entries")
    };
    drop(data);
    // Only for the whole month: filters would hide some of what goes.
    let can_delete = !filtered && count > 0;
    let ask_delete = move |month: YearMonth| {
        let count = store.data.peek().transactions.iter().filter(|t| month.contains(t.date)).count();
        let what = if count == 1 { "The 1 transaction".to_string() } else { format!("All {count} transactions") };
        store.ask(
            &format!("Delete everything in {}?", month.label()),
            &format!(
                "{what} in {} will be deleted, on your other devices too. Card, bank and savings balances that count them will change. Other months stay.",
                month.label()
            ),
            "Delete all",
            ConfirmAction::DeleteMonth(month),
        );
    };
    // With every month showing, ask which one.
    let start_delete = move |_| match month {
        Some(m) => ask_delete(m),
        None => picking_delete.set(true),
    };
    let delete_label = month.map_or_else(|| "Delete a month".to_string(), |m| format!("Delete all in {}", m.name()));

    rsx! {
        div { class: "page tx-page",
            header { class: "page-head",
                div { class: "wide-only", MonthPicker { labelled: true } }
                div { class: "head-actions",
                    button { class: "btn ghost wide-only", onclick: move |_| importing.set(true),
                        Svg { icon: Icon::Import, size: 18 }
                        "Import statement"
                    }
                    AddButton { label: "Add transaction", onclick: move |_| editor.set(Some(Editor::New(TxKind::Expense))) }
                }
            }
            // Phones: the month and "Delete all" are icons beside the search.
            div { class: "title-row",
                h1 { class: "page-title", "Transactions" }
                button {
                    class: "icon-btn phone-only",
                    "aria-label": "Import statement",
                    onclick: move |_| importing.set(true),
                    Svg { icon: Icon::Import, size: 20 }
                }
            }

            div { class: "filters", role: "search",
                label { class: "search",
                    Svg { icon: Icon::Search, size: 16 }
                    input {
                        r#type: "search",
                        placeholder: "Search names, notes or cards",
                        "aria-label": "Search transactions",
                        value: "{query}",
                        oninput: move |e| query.set(e.value()),
                    }
                }
                div { class: "tx-tools phone-only",
                    MonthPicker {}
                    if can_delete {
                        button {
                            class: "icon-btn danger",
                            "aria-label": "{delete_label}",
                            onclick: start_delete,
                            Svg { icon: Icon::Trash, size: 20 }
                        }
                    }
                }
                div { class: "segmented small wide-only", role: "radiogroup", "aria-label": "Show",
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
                            kind_filter.set(KindFilter::All);
                            query.set(String::new());
                        },
                        "Clear filters"
                    }
                }
            }

            p { class: "list-summary wide-only",
                "{count_label}"
                if spent > 0 { span { "Spent {cur.format(spent)}" } }
                if received > 0 { span { "Received {cur.format(received)}" } }
                if can_delete {
                    button {
                        class: "btn link delete-month",
                        onclick: start_delete,
                        Svg { icon: Icon::Trash, size: 16 }
                        "{delete_label}"
                    }
                }
            }

            if rows.is_empty() {
                div { class: "panel empty",
                    if filtered {
                        p { "No transactions match these filters." }
                    } else {
                        p {
                            if let Some(m) = month { "No transactions in {m.label()} yet." } else { "No transactions yet." }
                        }
                        button { class: "btn primary", onclick: move |_| editor.set(Some(Editor::New(TxKind::Expense))), "Add expense" }
                    }
                }
            } else {
                {by_month.into_iter().rev().map(|(m, days)| rsx! {
                    section { key: "{m.label()}", class: "tx-month",
                        h2 { class: "tx-month-name", "{m.label()}" }
                        div { class: "day-groups",
                            {days.into_iter().rev().map(|(day, txs)| {
                                let day_spent: i64 = txs.iter().filter(|t| t.kind == TxKind::Expense).map(|t| t.amount).sum();
                                let heading = day.format("%A, %B %-d").to_string();
                                rsx! {
                                    section { key: "{day}", class: "panel day-group",
                                        header { class: "day-head",
                                            h3 { "{heading}" }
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
                })}
            }
            if picking_delete() {
                MonthDialog {
                    title: "Delete which month?",
                    only: months,
                    on_pick: move |m| {
                        picking_delete.set(false);
                        if let Some(m) = m {
                            ask_delete(m);
                        }
                    },
                    on_close: move |_| picking_delete.set(false),
                }
            }
            if importing() {
                ImportDialog { on_close: move |_| importing.set(false) }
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
        TxKind::LoanReceived => (format!("Borrowed from {}", account.clone().unwrap_or_default()), None),
        TxKind::LoanPayment => (format!("Paid {}", account.clone().unwrap_or_default()), None),
        // A move goes into a bank account or e-wallet (`account`), or cash.
        TxKind::Move => {
            let to = tx.account.and_then(|a| data.debit_account(a)).map(|a| a.name.clone());
            match to {
                None if tx.is_withdrawal() => ("ATM withdrawal".to_string(), None),
                to => (format!("Moved to {}", to.unwrap_or_else(|| "cash".into())), None),
            }
        }
    };
    let deposit = tx.kind.is_savings() && data.is_security_deposit(tx.account);
    let pay_later = tx.kind == TxKind::CardPayment && data.is_pay_later(tx.account);
    drop(data);
    let income = tx.kind == TxKind::Income;
    let transfer = tx.kind.is_transfer();
    // Spending is money gone: shown as −₱200.00 in red. Income is +, and
    // transfers (card payments, savings) stay neutral since they aren't spending.
    let spent = tx.kind == TxKind::Expense;
    let amount = if income {
        format!("+{}", cur.format(tx.amount))
    } else if spent {
        format!("−{}", cur.format(tx.amount))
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
    let (title, mut meta) = match &tx.recipient {
        // A send: who it went to first, then what it was for.
        Some(to) if !tx.note.is_empty() => (format!("Sent to {to}"), format!("{}, {name}", tx.note)),
        Some(to) => (format!("Sent to {to}"), name.clone()),
        None if tx.kind == TxKind::Move && !tx.note.is_empty() => (name.clone(), tx.note.clone()),
        None if tx.kind == TxKind::Move => (name.clone(), String::new()),
        None if !tx.note.is_empty() => (tx.note.clone(), name.clone()),
        None if pay_later => ("Pay later payment".to_string(), name.clone()),
        None if deposit => ("Security deposit".to_string(), name.clone()),
        None if transfer => (tx.kind.label().to_string(), name.clone()),
        None => (name.clone(), name.clone()),
    };
    if tx.subscription.is_some() {
        meta = format!("{meta}, subscription");
    }
    if tx.kind == TxKind::Expense
        && let Some(card) = &account
    {
        meta = format!("{meta}, on {card}");
    }
    if tx.kind == TxKind::Move {
        let from = debit.clone().unwrap_or_else(|| "cash".into());
        meta = if meta.is_empty() { format!("from {from}") } else { format!("from {from}, {meta}") };
    } else if let Some(debit) = &debit {
        meta = match tx.kind {
            TxKind::Income | TxKind::SavingsWithdrawal | TxKind::LoanReceived => format!("{meta}, into {debit}"),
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
        "tx-amount spent"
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

/// The name of a card, loan, savings account, bank account or e-wallet.
fn account_name(data: &finance_core::AppData, id: u64) -> Option<String> {
    data.card(id)
        .map(|c| c.name.clone())
        .or_else(|| data.savings_account(id).map(|a| a.name.clone()))
        .or_else(|| data.debit_account(id).map(|a| a.name.clone()))
        .or_else(|| data.loan(id).map(|l| l.name.clone()))
}
