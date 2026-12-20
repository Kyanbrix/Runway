//! Credit-card installment plans on the Cards & savings page: the list under a
//! card's details, and the dialog that adds or edits a plan.

use chrono::NaiveDate;
use dioxus::prelude::*;
use finance_core::accounts::{first_bill_due, statement_close};
use finance_core::installments::MAX_MONTHS;
use finance_core::{Installment, InstallmentInput, PESO, YearMonth, cents_to_input, parse_amount};

use crate::components::charts::slot_class;
use crate::components::icons::{Icon, Svg};
use crate::components::widgets::Modal;
use crate::store::{ConfirmAction, use_store};

/// Plan lengths banks offer.
const MONTH_CHOICES: [u8; 7] = [3, 6, 9, 12, 18, 24, 36];

/// "Billed this month's Phone installment." / "Billed 3 installment portions."
pub fn installment_message(billed: &[String]) -> String {
    match billed {
        [one] => format!("Billed this month's {one} installment."),
        many => format!("Billed {} installment portions.", many.len()),
    }
}

/// A card's plans, active first. `on_open(None)` adds one, `Some(id)` edits.
#[component]
pub fn InstallmentList(card: u64, on_open: EventHandler<Option<u64>>) -> Element {
    let store = use_store();
    let mut plans: Vec<Installment> =
        store.data.read().installments.iter().filter(|p| p.card == card).cloned().collect();
    plans.sort_by_key(|p| (p.done(), std::cmp::Reverse(p.bought)));
    rsx! {
        div { class: "installments",
            div { class: "installments-head",
                h3 { class: "installments-title", "Installments" }
                button { class: "btn link", onclick: move |_| on_open.call(None),
                    Svg { icon: Icon::Plus, size: 15 }
                    "Add installment"
                }
            }
            if plans.is_empty() {
                p { class: "muted installments-empty", "Bought something on a monthly plan? Add it so only each month's portion counts." }
            } else {
                ul { class: "tx-list",
                    for plan in plans {
                        InstallmentRow { key: "{plan.id}", plan, on_open }
                    }
                }
            }
        }
    }
}

#[component]
fn InstallmentRow(plan: Installment, on_open: EventHandler<Option<u64>>) -> Element {
    let store = use_store();
    let data = store.data.read();
    let slot = data.category(plan.category_id).and_then(|c| c.color_slot);
    let last_due = data.portion_due(&plan, plan.months);
    drop(data);
    let cur = PESO;
    let done = plan.done();
    let monthly = plan.portion((plan.billed + 1).min(plan.months));
    let when = match last_due {
        _ if done => "Paid off".to_string(),
        Some(d) => format!("Last bill {}", d.format("%b %Y")),
        None => String::new(),
    };
    let id = plan.id;
    rsx! {
        li {
            button {
                class: if done { "tx-row sub-row paused" } else { "tx-row sub-row" },
                "aria-label": "Edit {plan.name}",
                onclick: move |_| on_open.call(Some(id)),
                span { class: "swatch {slot_class(slot)}" }
                span { class: "sub-body",
                    span { class: "tx-title", "{plan.name}" }
                    span { class: "tx-amount", "{cur.format(monthly)}/mo" }
                    span { class: "tx-meta sub-meta",
                        span { "{plan.billed} of {plan.months} billed" }
                        if !done {
                            span { "{cur.format_whole(plan.left())} left" }
                        }
                    }
                    span { class: if done { "tag sub-next" } else { "sub-next" }, "{when}" }
                }
                span { class: "tx-edit", Svg { icon: Icon::Pencil, size: 16 } }
            }
        }
    }
}

/// "0.79" → 79 hundredths of a percent. Empty means 0.
fn parse_rate(text: &str) -> Option<u32> {
    let text = text.trim().trim_end_matches('%').trim();
    if text.is_empty() {
        return Some(0);
    }
    let v: f64 = text.parse().ok()?;
    (0.0..=10.0).contains(&v).then(|| (v * 100.0).round() as u32)
}

#[component]
pub fn InstallmentDialog(card: u64, id: Option<u64>, on_close: EventHandler<()>) -> Element {
    let store = use_store();
    let today = (store.today)();
    let existing = id.and_then(|id| store.data.peek().installment(id).cloned());
    let mut name = use_signal(|| existing.as_ref().map(|p| p.name.clone()).unwrap_or_default());
    let mut price = use_signal(|| existing.as_ref().map(|p| cents_to_input(p.price)).unwrap_or_default());
    let mut months = use_signal(|| existing.as_ref().map(|p| p.months).unwrap_or(12));
    let mut rate = use_signal(|| {
        existing.as_ref().map(|p| format!("{}", p.addon_bps as f64 / 100.0)).unwrap_or_else(|| "0".into())
    });
    let mut bought = use_signal(|| existing.as_ref().map(|p| p.bought).unwrap_or(today));
    let mut category = use_signal(|| existing.as_ref().map(|p| p.category_id).unwrap_or(0));
    let mut paying_already = use_signal(|| false);
    let mut already_billed = use_signal(|| 1u8);
    let mut error = use_signal(|| None::<String>);

    let data = store.data.read();
    let categories = data.categories.clone();
    let the_card = data.card(card).cloned();
    drop(data);
    let Some(the_card) = the_card else { return rsx! {} };
    let cur = PESO;
    let billed = existing.as_ref().map(|p| p.billed).unwrap_or(0);
    let plan_name = existing.as_ref().map(|p| p.name.clone()).unwrap_or_default();
    let (remove_title, pay_off_title) = (format!("Remove {plan_name}?"), format!("Pay off {plan_name} now?"));
    let done = existing.as_ref().is_some_and(|p| p.done());
    let mut month_choices: Vec<u8> = MONTH_CHOICES.to_vec();
    if !month_choices.contains(&months()) {
        month_choices.push(months());
        month_choices.sort_unstable();
    }

    // What the plan works out to, as typed so far.
    let preview = {
        let cents = parse_amount(&price()).ok().filter(|c| *c > 0);
        cents.zip(parse_rate(&rate())).map(|(cents, bps)| {
            let sketch = Installment {
                id: 0,
                card,
                name: String::new(),
                category_id: 0,
                price: cents,
                months: months(),
                addon_bps: bps,
                bought: bought(),
                first_due: YearMonth::of(today),
                billed,
            };
            let each = cur.format(sketch.portion((billed + 1).min(months())));
            if existing.is_some() {
                format!("{each} a month for {} months. {billed} billed so far.", months())
            } else if paying_already() {
                let next = statement_close(&the_card, first_bill_due(&the_card, today));
                format!("{each} a month for {} months, next on the {} bill.", months(), next.format("%b %-d"))
            } else {
                let first = statement_close(&the_card, first_bill_due(&the_card, bought()));
                format!("{each} a month for {} months, first on the {} bill.", months(), first.format("%b %-d"))
            }
        })
    };

    let mut submit = move || {
        let cents = match parse_amount(&price()) {
            Ok(c) if c > 0 => c,
            Ok(_) => return error.set(Some("Enter the item's price.".into())),
            Err(e) => return error.set(Some(e.to_string())),
        };
        let Some(bps) = parse_rate(&rate()) else {
            return error.set(Some("Enter the monthly add-on rate as a percent, like 0.79.".into()));
        };
        if category() == 0 {
            return error.set(Some("Choose a category.".into()));
        }
        let input = InstallmentInput {
            card,
            name: name(),
            category_id: category(),
            price: cents,
            months: months(),
            addon_bps: bps,
            bought: bought(),
            already_billed: if paying_already() { already_billed() } else { 0 },
        };
        let mut result = Ok(());
        let mut recorded = Vec::new();
        store.update(|d| {
            result = match id {
                Some(id) => d.update_installment(id, input, today),
                None => d.add_installment(input, today).map(|_| ()),
            };
            if result.is_ok() {
                recorded = d.sync_installments(today);
            }
        });
        match result {
            Ok(()) => {
                on_close.call(());
                store.notify(if !recorded.is_empty() {
                    installment_message(&recorded)
                } else if id.is_some() {
                    "Installment updated. Changes apply from the next portion.".to_string()
                } else {
                    "Installment added.".to_string()
                });
            }
            Err(e) => error.set(Some(e.to_string())),
        }
    };

    rsx! {
        Modal {
            title: if id.is_some() { "Edit installment".to_string() } else { format!("Add installment on {}", the_card.name) },
            on_close: move |_| on_close.call(()),
            form {
                class: "tx-form",
                onsubmit: move |e| {
                    e.prevent_default();
                    submit();
                },
                div { class: "field-row",
                    label { class: "field grow",
                        span { class: "field-label", "Item" }
                        input {
                            r#type: "text",
                            placeholder: "e.g. Phone, laptop, aircon",
                            maxlength: "40",
                            value: "{name}",
                            onmounted: move |e| async move { let _ = e.set_focus(true).await; },
                            oninput: move |e| { name.set(e.value()); error.set(None); },
                        }
                    }
                    label { class: "field amount-field",
                        span { class: "field-label", "Price" }
                        div { class: "amount-input",
                            span { class: "currency-symbol", "{cur.symbol}" }
                            input { r#type: "text", inputmode: "decimal", placeholder: "0.00", value: "{price}", disabled: done,
                                oninput: move |e| { price.set(e.value()); error.set(None); } }
                        }
                    }
                }
                div { class: "field-row",
                    label { class: "field grow",
                        span { class: "field-label", "Months" }
                        select {
                            value: "{months}",
                            disabled: done,
                            onchange: move |e| if let Ok(v) = e.value().parse::<u8>() {
                                let v = v.clamp(1, MAX_MONTHS);
                                months.set(v);
                                // Keep "already billed" within the new length.
                                already_billed.set(already_billed().clamp(1, v.saturating_sub(1).max(1)));
                            },
                            for m in month_choices {
                                option { value: "{m}", selected: m == months(), "{m} months" }
                            }
                        }
                    }
                    label { class: "field grow",
                        span { class: "field-label", "Add-on rate a month" }
                        div { class: "amount-input",
                            input { r#type: "text", inputmode: "decimal", placeholder: "0", value: "{rate}", disabled: done,
                                oninput: move |e| { rate.set(e.value()); error.set(None); } }
                            span { class: "currency-symbol", "%" }
                        }
                    }
                }
                label { class: "field",
                    span { class: "field-label", "Bought on" }
                    input {
                        r#type: "date",
                        value: "{bought().format(\"%Y-%m-%d\")}",
                        disabled: billed > 0 || paying_already(),
                        oninput: move |e| if let Ok(d) = NaiveDate::parse_from_str(&e.value(), "%Y-%m-%d") { bought.set(d) },
                    }
                    if billed > 0 {
                        span { class: "field-hint", "Portions are already on bills, so the schedule stays as it is." }
                    }
                }
                fieldset { class: "field",
                    legend { class: "field-label", "Category" }
                    div { class: "chips",
                        {categories.iter().map(|c| {
                            let cid = c.id;
                            let on = category() == cid;
                            rsx! {
                                button {
                                    key: "{cid}",
                                    r#type: "button",
                                    class: if on { "chip on" } else { "chip" },
                                    "aria-pressed": "{on}",
                                    onclick: move |_| { category.set(cid); error.set(None); },
                                    span { class: "swatch {slot_class(c.color_slot)}" }
                                    "{c.name}"
                                }
                            }
                        })}
                    }
                }
                if existing.is_none() {
                    label { class: "check",
                        input {
                            r#type: "checkbox",
                            checked: paying_already(),
                            onchange: move |e| paying_already.set(e.checked()),
                        }
                        span {
                            "Already paying this?"
                            span { class: "field-hint block", "For a plan that started before you used Runway." }
                        }
                    }
                    if paying_already() {
                        label { class: "field",
                            span { class: "field-label", "Portions already billed" }
                            select {
                                value: "{already_billed}",
                                onchange: move |e| if let Ok(v) = e.value().parse::<u8>() { already_billed.set(v) },
                                for n in 1..months() {
                                    option { value: "{n}", selected: n == already_billed(), "{n} of {months()}" }
                                }
                            }
                            span { class: "field-hint", "These aren't added again: they're already in what you owe." }
                        }
                    }
                }
                if let Some(text) = preview {
                    p { class: "field-hint", "{text}" }
                }
                if let Some(msg) = error() {
                    p { class: "form-error", role: "alert", Svg { icon: Icon::Alert, size: 16 } "{msg}" }
                }
                div { class: "dialog-actions",
                    if let Some(pid) = id {
                        button {
                            r#type: "button",
                            class: "btn ghost danger-text push-left",
                            onclick: {
                                move |_| {
                                    on_close.call(());
                                    store.ask(
                                        &remove_title,
                                        "Runway stops billing its portions. Portions already billed stay in your expenses.",
                                        "Remove installment",
                                        ConfirmAction::DeleteInstallment(pid),
                                    );
                                }
                            },
                            Svg { icon: Icon::Trash, size: 16 }
                            "Remove"
                        }
                        if !done {
                            button {
                                r#type: "button",
                                class: "btn ghost",
                                onclick: move |_| {
                                    on_close.call(());
                                    store.ask(
                                        &pay_off_title,
                                        "Everything still left is added to this card's current bill today, and the plan ends.",
                                        "Pay off",
                                        ConfirmAction::PayOffInstallment(pid),
                                    );
                                },
                                "Pay off early"
                            }
                        }
                    }
                    button { r#type: "button", class: "btn ghost", onclick: move |_| on_close.call(()), "Cancel" }
                    button { r#type: "submit", class: "btn primary", if id.is_some() { "Save changes" } else { "Add installment" } }
                }
            }
        }
    }
}
