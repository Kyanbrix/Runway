//! Loans on the Cards page: how far along one is, and the form to
//! add or edit it.

use chrono::{Datelike, NaiveDate};
use dioxus::prelude::*;
use finance_core::{LoanInput, LoanStatus, PESO, YearMonth, cents_to_input, parse_amount};

use crate::components::icons::{Icon, Svg};
use crate::components::widgets::Modal;
use crate::pages::accounts::{ColorPicker, apply_color, format_date};
use crate::store::use_store;

#[component]
pub fn LoanFacts(status: LoanStatus) -> Element {
    let cur = PESO;
    let l = status;
    let share = if l.total > 0 { (l.total - l.left) as f64 / l.total as f64 * 100.0 } else { 0.0 };
    rsx! {
        if let Some((due, late)) = l.overdue {
            p { class: "inline-alert critical", role: "alert",
                Svg { icon: Icon::AlertOctagon, size: 16 }
                "{cur.format(late)} was due {due.format(\"%b %-d\")}. Pay it as soon as you can."
            }
        }
        div { class: "util",
            div { class: "meter ok", div { class: "meter-fill", style: "width: {share.clamp(0.0, 100.0)}%" } }
            div { class: "util-foot",
                span { "{l.payments_done} of {l.months} payments made" }
                span { "{cur.format_whole(l.total - l.left)} paid" }
            }
        }
        dl { class: "account-facts",
            if let Some((due, left)) = l.next {
                div {
                    dt { "Next payment" }
                    dd { "{cur.format(left)} on {due.format(\"%b %-d\")}" }
                }
            }
            div {
                dt { "Cash you got" }
                dd { "{cur.format(l.received)}" }
            }
            div {
                dt { "Interest and fees" }
                dd { "{cur.format(l.cost)}" }
            }
            if l.left > 0 {
                div {
                    dt { "Last payment" }
                    dd { "{format_date(l.last_due)}" }
                }
            }
        }
        p { class: "balance-note",
            if l.left > 0 {
                "Borrowed money isn't income, and paying it back isn't spending. Each month's payment is set aside from your plan."
            } else {
                "Paid off. Nothing left to pay."
            }
        }
    }
}

/// Where the borrowed money went, when adding a loan.
#[derive(Clone, Copy, PartialEq)]
enum Got {
    /// Already in a balance or in the transactions: nothing to record.
    Already,
    Cash,
    Account(u64),
}

#[component]
pub fn LoanDialog(id: Option<u64>, on_close: EventHandler<()>) -> Element {
    let store = use_store();
    let today = (store.today)();
    let existing = id.and_then(|id| store.data.peek().loan(id).cloned());
    let color = use_signal(|| existing.as_ref().and_then(|l| l.color_slot));
    let mut name = use_signal(|| existing.as_ref().map(|l| l.name.clone()).unwrap_or_default());
    let mut received = use_signal(|| existing.as_ref().map(|l| cents_to_input(l.received)).unwrap_or_default());
    let mut payment = use_signal(|| existing.as_ref().map(|l| cents_to_input(l.payment)).unwrap_or_default());
    let mut months = use_signal(|| existing.as_ref().map(|l| l.months.to_string()).unwrap_or_default());
    let mut first_due = use_signal(|| {
        let in_a_month = YearMonth::of(today).next().day(today.day());
        existing.as_ref().map(|l| l.first_due).unwrap_or(in_a_month).to_string()
    });
    let mut paid_before = use_signal(|| {
        existing.as_ref().filter(|l| l.paid_before > 0).map(|l| l.paid_before.to_string()).unwrap_or_default()
    });
    let mut got = use_signal(|| Got::Already);
    let mut got_on = use_signal(|| today.to_string());
    let mut error = use_signal(|| None::<String>);
    let cur = PESO;
    let accounts: Vec<(u64, String)> =
        store.data.read().debit_accounts.iter().map(|a| (a.id, a.name.clone())).collect();

    let parse_date = |s: String| NaiveDate::parse_from_str(&s, "%Y-%m-%d").ok();
    let started = parse_date(first_due()).is_some_and(|d| d <= today);
    // What the figures add up to, so a typo shows before saving.
    let sums = match (parse_amount(&received()), parse_amount(&payment()), months().trim().parse::<u8>()) {
        (Ok(r), Ok(p), Ok(m)) if r > 0 && p > 0 && m > 0 => Some((p * m as i64, p * m as i64 - r)),
        _ => None,
    };

    let submit = move || -> Result<(), String> {
        let amount = |s: String, what: &str| {
            parse_amount(&s).ok().filter(|c| *c > 0).ok_or(format!("Enter {what}."))
        };
        let input = LoanInput {
            name: name(),
            received: amount(received(), "how much cash you got")?,
            payment: amount(payment(), "how much each payment is")?,
            months: months().trim().parse().map_err(|_| "Enter how many payments there are, like 6.")?,
            first_due: parse_date(first_due()).ok_or("Pick the first due date.")?,
            paid_before: match paid_before().trim() {
                "" => 0,
                n => n.parse().map_err(|_| "Enter how many payments you've already made, like 2.")?,
            },
        };
        let debit = match got() {
            Got::Already => None,
            Got::Cash => Some(None),
            Got::Account(id) => Some(Some(id)),
        };
        let into = match debit {
            Some(debit) => {
                let date = parse_date(got_on())
                    .filter(|d| *d <= today)
                    .ok_or("Pick the day you got the money, up to today.")?;
                Some((date, debit))
            }
            None => None,
        };
        let mut result = Ok(());
        store.update(|d| {
            result = match id {
                Some(id) => d.update_loan(id, input).and_then(|_| apply_color(d, id, color())),
                None => d.add_loan(input, into, today).and_then(|new| apply_color(d, new, color())),
            }
        });
        result.map_err(|e| e.to_string())?;
        store.notify(if id.is_some() { "Loan updated." } else { "Loan added." });
        Ok(())
    };

    rsx! {
        Modal { title: if id.is_some() { "Edit loan" } else { "Add loan" }, on_close: move |_| on_close.call(()),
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
                    span { class: "field-label", "Name" }
                    input {
                        r#type: "text",
                        placeholder: "e.g. Maya loan, Atome cash loan",
                        maxlength: "40",
                        value: "{name}",
                        onmounted: move |e| async move { let _ = e.set_focus(true).await; },
                        oninput: move |e| { name.set(e.value()); error.set(None); },
                    }
                }
                div { class: "field-row",
                    label { class: "field grow",
                        span { class: "field-label", "Cash you got" }
                        div { class: "amount-input",
                            span { class: "currency-symbol", "{cur.symbol}" }
                            input { r#type: "text", inputmode: "decimal", placeholder: "0", value: "{received}",
                                oninput: move |e| { received.set(e.value()); error.set(None); } }
                        }
                    }
                    label { class: "field grow",
                        span { class: "field-label", "Each payment" }
                        div { class: "amount-input",
                            span { class: "currency-symbol", "{cur.symbol}" }
                            input { r#type: "text", inputmode: "decimal", placeholder: "0", value: "{payment}",
                                oninput: move |e| { payment.set(e.value()); error.set(None); } }
                        }
                    }
                }
                div { class: "field-row",
                    label { class: "field grow",
                        span { class: "field-label", "Monthly payments" }
                        input { r#type: "text", inputmode: "numeric", placeholder: "How many, e.g. 6", value: "{months}",
                            oninput: move |e| { months.set(e.value()); error.set(None); } }
                    }
                    label { class: "field grow",
                        span { class: "field-label", "First payment due" }
                        input { r#type: "date", value: "{first_due}",
                            oninput: move |e| { first_due.set(e.value()); error.set(None); } }
                    }
                }
                p { class: "field-hint",
                    match sums {
                        Some((total, cost)) if cost >= 0 => rsx! {
                            "You pay back {cur.format(total)}: {cur.format(cost)} of it is interest and fees."
                        },
                        Some((total, _)) => rsx! {
                            "The payments add up to {cur.format(total)}, less than you got. Check the figures."
                        },
                        None => rsx! { "Paying it all at once? Enter 1 monthly payment." },
                    }
                }
                if started || !paid_before().is_empty() {
                    label { class: "field",
                        span { class: "field-label", "Payments already made" }
                        input { r#type: "text", inputmode: "numeric", placeholder: "0", value: "{paid_before}",
                            oninput: move |e| { paid_before.set(e.value()); error.set(None); } }
                        span { class: "field-hint",
                            "Leave out payments that are in your transactions. Open each of those and choose this loan instead."
                        }
                    }
                }
                if id.is_none() {
                    fieldset { class: "field",
                        legend { class: "field-label", "Where did the money go?" }
                        div { class: "chips",
                            for (value, label) in [(Got::Already, "Already in Runway".to_string()), (Got::Cash, "Cash".to_string())]
                                .into_iter()
                                .chain(accounts.iter().map(|(id, name)| (Got::Account(*id), name.clone())))
                            {
                                button {
                                    key: "{label}",
                                    r#type: "button",
                                    class: if got() == value { "chip on" } else { "chip" },
                                    "aria-pressed": "{got() == value}",
                                    onclick: move |_| { got.set(value); error.set(None); },
                                    "{label}"
                                }
                            }
                        }
                        span { class: "field-hint",
                            if got() == Got::Already {
                                "Nothing is recorded. If it's listed as income, open that entry and choose this loan under \"Where did it come from?\"."
                            } else {
                                "It's recorded as money you borrowed, so it doesn't count as income."
                            }
                        }
                    }
                    if got() != Got::Already {
                        label { class: "field",
                            span { class: "field-label", "Day you got it" }
                            input { r#type: "date", max: "{today}", value: "{got_on}",
                                oninput: move |e| { got_on.set(e.value()); error.set(None); } }
                        }
                    }
                }
                ColorPicker { value: color }
                if let Some(msg) = error() {
                    p { class: "form-error", role: "alert", Svg { icon: Icon::Alert, size: 16 } "{msg}" }
                }
                div { class: "dialog-actions",
                    button { r#type: "button", class: "btn ghost", onclick: move |_| on_close.call(()), "Cancel" }
                    button { r#type: "submit", class: "btn primary", if id.is_some() { "Save changes" } else { "Add loan" } }
                }
            }
        }
    }
}
