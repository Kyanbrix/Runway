//! Credit cards (limits, statements, due dates) and savings accounts.

use chrono::NaiveDate;
use dioxus::prelude::*;
use finance_core::{
    PESO,
    CardInput, CardStatus, HEALTHY_UTILIZATION, SavingsStatus, TxKind, card_statuses,
    cents_to_input, parse_amount, savings_statuses,
};

use crate::components::icons::{Icon, Svg};
use crate::components::widgets::Modal;
use crate::store::{ConfirmAction, Editor, use_store};

#[derive(Clone, Copy, PartialEq)]
enum Dialog {
    Card(Option<u64>),
    Savings(Option<u64>),
}

pub fn due_phrase(days: i64) -> String {
    match days {
        0 => "today".into(),
        1 => "tomorrow".into(),
        n => format!("in {n} days"),
    }
}

#[component]
pub fn Accounts() -> Element {
    let store = use_store();
    let mut dialog = use_signal(|| None::<Dialog>);
    let today = (store.today)();
    let month = (store.month)();
    let data = store.data.read();
    let cards = card_statuses(&data, today, finance_core::YearMonth::of(today));
    let savings = savings_statuses(&data, month);
    drop(data);
    let cur = PESO;
    let owed: i64 = cards.iter().map(|c| c.balance).sum();
    let limit: i64 = cards.iter().map(|c| c.limit).sum();
    let saved: i64 = savings.iter().map(|a| a.balance).sum();

    rsx! {
        div { class: "page",
            h1 { class: "page-title", "Cards & savings" }
            p { class: "page-lede",
                "Card purchases count as spending the day you make them. Paying the card later moves money, it doesn't spend it twice."
            }

            dl { class: "figures three",
                div { class: "figure",
                    dt { "Owed on cards" }
                    dd {
                        span { class: "figure-value", "{cur.format_whole(owed)}" }
                        if limit > 0 {
                            span { class: "figure-note", "of {cur.format_whole(limit)} total limit" }
                        }
                    }
                }
                div { class: "figure",
                    dt { "In savings" }
                    dd { span { class: "figure-value", "{cur.format_whole(saved)}" } }
                }
                div { class: if saved < owed { "figure negative" } else { "figure" },
                    dt { "Savings minus card debt" }
                    dd {
                        span { class: "figure-value",
                            if saved < owed { "−{cur.format_whole(owed - saved)}" } else { "{cur.format_whole(saved - owed)}" }
                        }
                    }
                }
            }

            section { class: "panel",
                header { class: "panel-head",
                    div {
                        h2 { class: "panel-title", "Credit cards" }
                        p { class: "panel-sub", "Keep each card under 30% of its limit and pay the full statement by the due date." }
                    }
                    button { class: "btn ghost", onclick: move |_| dialog.set(Some(Dialog::Card(None))),
                        Svg { icon: Icon::Plus, size: 16 } "Add card"
                    }
                }
                if cards.is_empty() {
                    div { class: "empty",
                        Svg { icon: Icon::Card, size: 28 }
                        p { "Add your credit cards to track what you owe, your limits and when each bill is due." }
                        button { class: "btn primary", onclick: move |_| dialog.set(Some(Dialog::Card(None))), "Add a card" }
                    }
                } else {
                    div { class: "account-grid",
                        for c in cards {
                            CardTile { key: "{c.card_id}", status: c, on_edit: move |id| dialog.set(Some(Dialog::Card(Some(id)))) }
                        }
                    }
                }
            }

            section { class: "panel",
                header { class: "panel-head",
                    div {
                        h2 { class: "panel-title", "Savings" }
                        p { class: "panel-sub", "Move your savings goal out on payday, before it gets spent." }
                    }
                    button { class: "btn ghost", onclick: move |_| dialog.set(Some(Dialog::Savings(None))),
                        Svg { icon: Icon::Plus, size: 16 } "Add savings account"
                    }
                }
                if savings.is_empty() {
                    div { class: "empty",
                        Svg { icon: Icon::PiggyBank, size: 28 }
                        p { "Add your savings account to track deposits and see your goals fill up." }
                        button { class: "btn primary", onclick: move |_| dialog.set(Some(Dialog::Savings(None))), "Add savings account" }
                    }
                } else {
                    div { class: "account-grid",
                        for a in savings {
                            SavingsTile { key: "{a.account_id}", status: a, on_edit: move |id| dialog.set(Some(Dialog::Savings(Some(id)))) }
                        }
                    }
                }
            }
        }

        match dialog() {
            Some(Dialog::Card(id)) => rsx! { CardDialog { id, on_close: move |_| dialog.set(None) } },
            Some(Dialog::Savings(id)) => rsx! { SavingsDialog { id, on_close: move |_| dialog.set(None) } },
            None => rsx! {},
        }
    }
}

#[component]
fn CardTile(status: CardStatus, on_edit: EventHandler<u64>) -> Element {
    let store = use_store();
    let mut editor = store.editor;
    let cur = PESO;
    let c = status;
    let id = c.card_id;
    let pct = (c.utilization * 100.0).round();
    let state = if c.utilization >= 0.9 {
        "critical"
    } else if c.utilization > HEALTHY_UTILIZATION {
        "warning"
    } else {
        "ok"
    };
    let healthy_at = HEALTHY_UTILIZATION * 100.0;
    let due_date = c.next_due.format("%b %-d").to_string();
    let due_when = due_phrase(c.days_until_due);
    let close_date = c.statement_close.format("%b %-d").to_string();
    let name = c.name.clone();

    rsx! {
        article { class: "account-tile",
            header { class: "account-head",
                span { class: "account-icon", Svg { icon: Icon::Card, size: 18 } }
                h3 { "{c.name}" }
                button { class: "icon-btn", "aria-label": "Edit {c.name}", onclick: move |_| on_edit.call(id),
                    Svg { icon: Icon::Pencil, size: 16 }
                }
            }
            if let Some((date, unpaid)) = c.overdue {
                p { class: "inline-alert critical", role: "alert",
                    Svg { icon: Icon::AlertOctagon, size: 16 }
                    "{cur.format(unpaid)} was due {date.format(\"%b %-d\")}. Pay it as soon as you can."
                }
            }
            div { class: "account-balance",
                span { class: "big-figure", "{cur.format(c.balance)}" }
                span { class: "muted", "owed of {cur.format_whole(c.limit)}" }
            }
            div { class: "util",
                div { class: "meter {state}",
                    div { class: "meter-fill", style: "width: {(c.utilization * 100.0).clamp(0.0, 100.0)}%" }
                    span { class: "util-mark", style: "left: {healthy_at}%", title: "30% of the limit" }
                }
                div { class: "util-foot",
                    span { "{pct:.0}% used" }
                    span { "{cur.format_whole(c.available)} available" }
                }
            }
            dl { class: "account-facts",
                div {
                    dt { "Payment due" }
                    dd { "{due_date} " span { class: "muted", "({due_when})" } }
                }
                if c.statement_open {
                    div {
                        dt { "Next bill so far" }
                        dd { "{cur.format(c.amount_due)} " span { class: "muted", "(closes {close_date})" } }
                    }
                } else {
                    div {
                        dt { "Statement to pay" }
                        dd { if c.amount_due > 0 { "{cur.format(c.amount_due)}" } else { "Paid" } }
                    }
                }
                div {
                    dt { "Bought this month" }
                    dd { "{cur.format(c.month_purchases)}" }
                }
                if c.monthly_interest > 0 {
                    div {
                        dt { "Interest if unpaid" }
                        dd { "≈ {cur.format_whole(c.monthly_interest)} a month" }
                    }
                }
            }
            div { class: "button-row",
                button {
                    class: if (c.amount_due > 0 && !c.statement_open) || c.overdue.is_some() { "btn primary small" } else { "btn ghost small" },
                    onclick: move |_| editor.set(Some(Editor::Transfer { kind: TxKind::CardPayment, account: Some(id), goal: None })),
                    "Record payment"
                }
                button {
                    class: "btn ghost small danger-text push-left",
                    onclick: move |_| store.ask(
                        &format!("Remove {name}?"),
                        "Its payments are deleted. Purchases made with it stay in your spending, marked as cash.",
                        "Remove card",
                        ConfirmAction::DeleteCard(id),
                    ),
                    "Remove"
                }
            }
        }
    }
}

#[component]
fn SavingsTile(status: SavingsStatus, on_edit: EventHandler<u64>) -> Element {
    let store = use_store();
    let mut editor = store.editor;
    let cur = PESO;
    let a = status;
    let id = a.account_id;
    let name = a.name.clone();
    let net = a.deposited - a.withdrawn;
    rsx! {
        article { class: "account-tile",
            header { class: "account-head",
                span { class: "account-icon savings", Svg { icon: Icon::PiggyBank, size: 18 } }
                h3 { "{a.name}" }
                button { class: "icon-btn", "aria-label": "Edit {a.name}", onclick: move |_| on_edit.call(id),
                    Svg { icon: Icon::Pencil, size: 16 }
                }
            }
            div { class: "account-balance",
                span { class: "big-figure", "{cur.format(a.balance)}" }
                span { class: "muted", "balance" }
            }
            dl { class: "account-facts",
                div {
                    dt { "Put in this month" }
                    dd { "{cur.format(a.deposited)}" }
                }
                div {
                    dt { "Taken out this month" }
                    dd { "{cur.format(a.withdrawn)}" }
                }
                div {
                    dt { "Net this month" }
                    dd { class: if net < 0 { "negative" } else { "" },
                        if net < 0 { "−{cur.format(-net)}" } else { "+{cur.format(net)}" }
                    }
                }
            }
            div { class: "button-row",
                button {
                    class: "btn primary small",
                    onclick: move |_| editor.set(Some(Editor::Transfer { kind: TxKind::SavingsDeposit, account: Some(id), goal: None })),
                    "Put in"
                }
                button {
                    class: "btn ghost small",
                    onclick: move |_| editor.set(Some(Editor::Transfer { kind: TxKind::SavingsWithdrawal, account: Some(id), goal: None })),
                    "Take out"
                }
                button {
                    class: "btn ghost small danger-text push-left",
                    onclick: move |_| store.ask(
                        &format!("Remove {name}?"),
                        "Its deposits and withdrawals are deleted, and goals lose the money saved through it.",
                        "Remove account",
                        ConfirmAction::DeleteSavings(id),
                    ),
                    "Remove"
                }
            }
        }
    }
}

fn day_options() -> impl Iterator<Item = u8> {
    1..=31
}

#[component]
fn CardDialog(id: Option<u64>, on_close: EventHandler<()>) -> Element {
    let store = use_store();
    let today = (store.today)();
    let existing = id.and_then(|id| store.data.peek().card(id).cloned());
    let mut name = use_signal(|| existing.as_ref().map(|c| c.name.clone()).unwrap_or_default());
    let mut limit = use_signal(|| existing.as_ref().map(|c| cents_to_input(c.limit)).unwrap_or_default());
    let mut due_day = use_signal(|| existing.as_ref().map(|c| c.due_day).unwrap_or(15));
    let mut statement_day = use_signal(|| existing.as_ref().and_then(|c| c.statement_day));
    let mut apr = use_signal(|| {
        existing
            .as_ref()
            .filter(|c| c.apr_bps > 0)
            .map(|c| format!("{}", c.apr_bps as f64 / 100.0))
            .unwrap_or_default()
    });
    let mut owed = use_signal(|| {
        existing.as_ref().map(|c| cents_to_input(c.opening_balance)).unwrap_or_default()
    });
    let opening_date = existing.as_ref().map(|c| c.opening_date).unwrap_or(today);
    let mut error = use_signal(|| None::<String>);
    let cur = PESO;
    let title = if id.is_some() { "Edit card" } else { "Add credit card" };

    let mut submit = move || {
        let Ok(limit_c) = parse_amount(&limit()) else {
            return error.set(Some("Enter the credit limit, e.g. 50000.".into()));
        };
        let owed_c = if owed().trim().is_empty() {
            0
        } else {
            match parse_amount(&owed()) {
                Ok(v) => v,
                Err(e) => return error.set(Some(e.to_string())),
            }
        };
        let apr_bps = if apr().trim().is_empty() {
            0
        } else {
            match apr().trim().trim_end_matches('%').parse::<f64>() {
                Ok(v) if (0.0..=200.0).contains(&v) => (v * 100.0).round() as u32,
                _ => return error.set(Some("Interest rate should be a yearly percentage, like 24.".into())),
            }
        };
        let input = CardInput {
            name: name(),
            limit: limit_c,
            due_day: due_day(),
            statement_day: statement_day(),
            apr_bps,
            opening_balance: owed_c,
            opening_date,
        };
        let mut result = Ok(());
        match id {
            Some(id) => store.update(|d| result = d.update_card(id, input)),
            None => store.update(|d| result = d.add_card(input).map(|_| ())),
        }
        match result {
            Ok(()) => {
                on_close.call(());
                store.notify(if id.is_some() { "Card updated." } else { "Card added." }, None);
            }
            Err(e) => error.set(Some(e.to_string())),
        }
    };

    let opening_label = format_date(opening_date);
    rsx! {
        Modal { title: title.to_string(), on_close: move |_| on_close.call(()),
            form {
                class: "tx-form",
                onsubmit: move |e| {
                    e.prevent_default();
                    submit();
                },
                label { class: "field",
                    span { class: "field-label", "Card name" }
                    input {
                        r#type: "text",
                        placeholder: "e.g. BPI Gold, Visa",
                        maxlength: "40",
                        value: "{name}",
                        onmounted: move |e| async move { let _ = e.set_focus(true).await; },
                        oninput: move |e| { name.set(e.value()); error.set(None); },
                    }
                }
                div { class: "field-row",
                    label { class: "field grow",
                        span { class: "field-label", "Credit limit" }
                        div { class: "amount-input",
                            span { class: "currency-symbol", "{cur.symbol}" }
                            input { r#type: "text", inputmode: "decimal", placeholder: "0", value: "{limit}",
                                oninput: move |e| { limit.set(e.value()); error.set(None); } }
                        }
                    }
                    label { class: "field grow",
                        span { class: "field-label", "Owed right now" }
                        div { class: "amount-input",
                            span { class: "currency-symbol", "{cur.symbol}" }
                            input { r#type: "text", inputmode: "decimal", placeholder: "0", value: "{owed}",
                                oninput: move |e| { owed.set(e.value()); error.set(None); } }
                        }
                    }
                }
                p { class: "field-hint",
                    "\"Owed right now\" is your balance on {opening_label}. Purchases you add after that are counted on top."
                }
                div { class: "field-row",
                    label { class: "field grow",
                        span { class: "field-label", "Payment due day" }
                        select {
                            value: "{due_day}",
                            onchange: move |e| if let Ok(v) = e.value().parse() { due_day.set(v) },
                            for d in day_options() {
                                option { value: "{d}", selected: d == due_day(), "{ordinal(d)} of the month" }
                            }
                        }
                    }
                    label { class: "field grow",
                        span { class: "field-label", "Statement closes" }
                        select {
                            value: statement_day().map(|d| d.to_string()).unwrap_or_default(),
                            onchange: move |e| statement_day.set(e.value().parse().ok()),
                            option { value: "", selected: statement_day().is_none(), "Not sure (3 weeks before due)" }
                            for d in day_options() {
                                option { value: "{d}", selected: statement_day() == Some(d), "{ordinal(d)} of the month" }
                            }
                        }
                    }
                }
                label { class: "field",
                    span { class: "field-label", "Interest rate per year (optional)" }
                    input { r#type: "text", inputmode: "decimal", placeholder: "e.g. 36 (3% a month)", value: "{apr}",
                        oninput: move |e| { apr.set(e.value()); error.set(None); } }
                }
                if let Some(msg) = error() {
                    p { class: "form-error", role: "alert", Svg { icon: Icon::Alert, size: 16 } "{msg}" }
                }
                div { class: "dialog-actions",
                    button { r#type: "button", class: "btn ghost", onclick: move |_| on_close.call(()), "Cancel" }
                    button { r#type: "submit", class: "btn primary", if id.is_some() { "Save changes" } else { "Add card" } }
                }
            }
        }
    }
}

#[component]
fn SavingsDialog(id: Option<u64>, on_close: EventHandler<()>) -> Element {
    let store = use_store();
    let existing = id.and_then(|id| store.data.peek().savings_account(id).cloned());
    let mut name = use_signal(|| existing.as_ref().map(|a| a.name.clone()).unwrap_or_default());
    let mut opening = use_signal(|| {
        existing.as_ref().map(|a| cents_to_input(a.opening_balance)).unwrap_or_default()
    });
    let mut error = use_signal(|| None::<String>);
    let cur = PESO;

    let mut submit = move || {
        let amount = if opening().trim().is_empty() {
            0
        } else {
            match parse_amount(&opening()) {
                Ok(v) => v,
                Err(e) => return error.set(Some(e.to_string())),
            }
        };
        let mut result = Ok(());
        match id {
            Some(id) => store.update(|d| result = d.update_savings(id, &name(), amount)),
            None => store.update(|d| result = d.add_savings(&name(), amount).map(|_| ())),
        }
        match result {
            Ok(()) => {
                on_close.call(());
                store.notify(if id.is_some() { "Savings account updated." } else { "Savings account added." }, None);
            }
            Err(e) => error.set(Some(e.to_string())),
        }
    };

    rsx! {
        Modal {
            title: if id.is_some() { "Edit savings account".to_string() } else { "Add savings account".to_string() },
            on_close: move |_| on_close.call(()),
            form {
                class: "tx-form",
                onsubmit: move |e| {
                    e.prevent_default();
                    submit();
                },
                label { class: "field",
                    span { class: "field-label", "Account name" }
                    input {
                        r#type: "text",
                        placeholder: "e.g. Digital bank savings",
                        maxlength: "40",
                        value: "{name}",
                        onmounted: move |e| async move { let _ = e.set_focus(true).await; },
                        oninput: move |e| { name.set(e.value()); error.set(None); },
                    }
                }
                label { class: "field",
                    span { class: "field-label", "Balance before using Runway" }
                    div { class: "amount-input",
                        span { class: "currency-symbol", "{cur.symbol}" }
                        input { r#type: "text", inputmode: "decimal", placeholder: "0", value: "{opening}",
                            oninput: move |e| { opening.set(e.value()); error.set(None); } }
                    }
                    span { class: "field-hint", "Record later deposits and withdrawals with Put in and Take out." }
                }
                if let Some(msg) = error() {
                    p { class: "form-error", role: "alert", Svg { icon: Icon::Alert, size: 16 } "{msg}" }
                }
                div { class: "dialog-actions",
                    button { r#type: "button", class: "btn ghost", onclick: move |_| on_close.call(()), "Cancel" }
                    button { r#type: "submit", class: "btn primary", if id.is_some() { "Save changes" } else { "Add account" } }
                }
            }
        }
    }
}

pub fn ordinal(n: u8) -> String {
    let suffix = match (n % 10, n % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

pub fn format_date(d: NaiveDate) -> String {
    d.format("%b %-d, %Y").to_string()
}
