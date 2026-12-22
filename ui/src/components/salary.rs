//! "Did your salary arrive?": asked on Overview when payday is near, until the
//! user says yes. Only then does the salary reach the balance.

use chrono::NaiveDate;
use dioxus::prelude::*;
use finance_core::{ExpectedSalary, PESO, cents_to_input, parse_amount};

use crate::components::icons::{Icon, Svg};
use crate::components::widgets::Modal;
use crate::store::{Store, Undo, use_store};

/// "Dec 28-29", "Jan 29 - Feb 1" or "Dec 29".
pub fn day_range(from: Option<NaiveDate>, to: NaiveDate) -> String {
    let day = |d: NaiveDate| d.format("%b %-d").to_string();
    match from {
        Some(from) if from.format("%m").to_string() == to.format("%m").to_string() && from < to => {
            format!("{}–{}", day(from), to.format("%-d"))
        }
        Some(from) if from < to => format!("{} – {}", day(from), day(to)),
        _ => day(to),
    }
}

fn record(store: Store, pay: ExpectedSalary, date: NaiveDate, amount: i64, in_balance: bool) -> Result<(), String> {
    let mut result = Err(String::new());
    store.update(|d| result = d.salary_arrived(pay, date, amount, in_balance).map_err(|e| e.to_string()));
    let id = result?;
    let message = match (amount, in_balance) {
        (0, _) => "Noted: this pay didn't come.".to_string(),
        (_, true) => "Salary marked as arrived.".to_string(),
        _ => format!("Salary of {} added.", PESO.format_whole(amount)),
    };
    store.notify_undo(message, Undo::Salary(id));
    Ok(())
}

#[component]
pub fn SalaryQuestion() -> Element {
    let store = use_store();
    let mut dialog = use_signal(|| false);
    let mut snoozed = store.salary_snoozed;
    let today = (store.today)();
    let data = store.data.read();
    let Some(pay) = data.salary_to_confirm(today) else { return rsx! {} };
    let Some((name, balance_date)) = data.debit_account(pay.account).map(|a| (a.name.clone(), a.balance_date)) else {
        return rsx! {};
    };
    drop(data);
    if snoozed() == Some(today) && !dialog() {
        return rsx! {};
    }
    let late = pay.latest < today;
    let when = day_range(Some(pay.earliest), pay.latest);
    rsx! {
        section { class: "panel salary-ask", "aria-label": "Salary",
            span { class: "payday-icon", Svg { icon: Icon::Calendar, size: 18 } }
            div {
                h2 { class: "panel-title", "Did your salary arrive?" }
                p { class: "salary-ask-text",
                    "{PESO.format_whole(pay.amount)} to {name}, "
                    if late { "expected {when}. It isn't in your balance until you say yes." } else { "expected around {when}." }
                }
            }
            div { class: "salary-ask-actions",
                button {
                    class: "btn primary",
                    onclick: move |_| {
                        // Balance copied today: it may have the salary already.
                        if balance_date == today || record(store, pay, today, pay.amount, false).is_err() {
                            dialog.set(true);
                        }
                    },
                    "Yes, today"
                }
                button { class: "btn ghost", onclick: move |_| dialog.set(true), "Another day or amount" }
                button { class: "btn ghost", onclick: move |_| snoozed.set(Some(today)), "Not yet" }
            }
        }
        if dialog() {
            SalaryDialog { pay, name, balance_date, on_close: move |_| dialog.set(false) }
        }
    }
}

#[component]
fn SalaryDialog(pay: ExpectedSalary, name: String, balance_date: NaiveDate, on_close: EventHandler<()>) -> Element {
    let store = use_store();
    let today = (store.today)();
    let mut date = use_signal(|| today.to_string());
    let mut amount = use_signal(|| cents_to_input(pay.amount));
    let mut in_balance = use_signal(|| true);
    let mut error = use_signal(|| None::<String>);
    let picked = NaiveDate::parse_from_str(&date(), "%Y-%m-%d").ok();
    let same_day = picked == Some(balance_date);
    let before_balance = picked.is_some_and(|d| d < balance_date);

    let submit = move || -> Result<(), String> {
        let day = picked.filter(|d| *d <= today).ok_or("Pick the day it arrived, up to today.")?;
        let cents = parse_amount(&amount.peek()).map_err(|e| e.to_string())?;
        record(store, pay, day, cents, same_day && *in_balance.peek())
    };
    rsx! {
        Modal { title: "Salary arrived", on_close: move |_| on_close.call(()),
            form {
                class: "tx-form",
                onsubmit: move |e| {
                    e.prevent_default();
                    match submit() {
                        Ok(()) => on_close.call(()),
                        Err(e) => error.set(Some(e)),
                    }
                },
                label { class: "field",
                    span { class: "field-label", "Day it arrived" }
                    input { r#type: "date", max: "{today}", value: "{date}",
                        oninput: move |e| { date.set(e.value()); error.set(None); } }
                }
                label { class: "field",
                    span { class: "field-label", "Amount" }
                    div { class: "amount-input",
                        span { class: "currency-symbol", "{PESO.symbol}" }
                        input { r#type: "text", inputmode: "decimal", value: "{amount}",
                            oninput: move |e| { amount.set(e.value()); error.set(None); } }
                    }
                    span { class: "field-hint", "Change it if you got more or less, like 13th month pay. Enter 0 if this pay never came." }
                }
                if same_day {
                    label { class: "salary-check",
                        input { r#type: "checkbox", checked: in_balance(), onchange: move |e| in_balance.set(e.checked()) }
                        span { "The {name} balance I entered that day already includes it" }
                    }
                } else if before_balance {
                    p { class: "field-hint", "You updated the {name} balance after that day, so the balance already includes it and won't change." }
                }
                if let Some(msg) = error() {
                    p { class: "form-error", role: "alert", Svg { icon: Icon::Alert, size: 16 } "{msg}" }
                }
                div { class: "dialog-actions",
                    button { r#type: "button", class: "btn ghost", onclick: move |_| on_close.call(()), "Cancel" }
                    button { r#type: "submit", class: "btn primary", "Save" }
                }
            }
        }
    }
}
