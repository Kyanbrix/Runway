//! Monthly subscriptions. Runway records each charge as an expense on its
//! billing day and sets aside the ones still to come in this month's plan.

use chrono::Datelike;
use dioxus::prelude::*;
use finance_core::{PESO, Subscription, SubscriptionInput, YearMonth, cents_to_input, parse_amount};

use super::accounts::ordinal;
use crate::components::charts::slot_class;
use crate::components::icons::{Icon, Svg};
use crate::components::widgets::Modal;
use crate::store::{ConfirmAction, Page, use_store};
use crate::subscription_message;

#[component]
pub fn Subscriptions() -> Element {
    let store = use_store();
    let mut dialog = use_signal(|| None::<Option<u64>>);
    let today = (store.today)();
    let month = YearMonth::of(today);
    let data = store.data.read();
    let mut subs = data.subscriptions.clone();
    let monthly = data.subscriptions_monthly_total();
    let upcoming = data.upcoming_charges(month, today);
    let salary = data.settings.salary;
    drop(data);
    let cur = PESO;
    let still_due: i64 = upcoming.iter().map(|c| c.amount).sum();
    // Active ones by next charge, paused ones last.
    subs.sort_by_key(|s| (s.paused, s.next_charge(today)));
    let share = if salary > 0 { Some((monthly as f64 / salary as f64 * 100.0).round()) } else { None };

    rsx! {
        div { class: "page",
            header { class: "page-head",
                h1 { class: "page-title", "Subscriptions" }
                div { class: "head-actions",
                    button { class: "btn primary", onclick: move |_| dialog.set(Some(None)),
                        Svg { icon: Icon::Plus, size: 16 } "Add subscription"
                    }
                }
            }
            p { class: "page-lede",
                "Runway adds each charge to your expenses on its billing day, on the card it's billed to. Charges still to come are set aside from your daily allowance."
            }

            if subs.is_empty() {
                section { class: "panel",
                    div { class: "empty",
                        Svg { icon: Icon::Repeat, size: 28 }
                        h2 { class: "panel-title", "No subscriptions yet" }
                        p { "Add the things you pay for every month: streaming, music, phone plan, internet, gym, cloud storage." }
                        button { class: "btn primary", onclick: move |_| dialog.set(Some(None)), "Add a subscription" }
                    }
                }
            } else {
                dl { class: "figures three",
                    div { class: "figure",
                        dt { "Every month" }
                        dd {
                            span { class: "figure-value", "{cur.format_whole(monthly)}" }
                            if let Some(p) = share {
                                span { class: "figure-note", "{p:.0}% of your take-home pay" }
                            }
                        }
                    }
                    div { class: "figure",
                        dt { "Every year" }
                        dd { span { class: "figure-value", "{cur.format_whole(monthly * 12)}" } }
                    }
                    div { class: "figure",
                        dt { "Still to come this month" }
                        dd {
                            span { class: "figure-value", "{cur.format_whole(still_due)}" }
                            span { class: "figure-note",
                                if upcoming.is_empty() { "All charged for {month.name()}" } else { "Set aside from your allowance" }
                            }
                        }
                    }
                }

                section { class: "panel",
                    ul { class: "tx-list",
                        for s in subs {
                            SubRow { key: "{s.id}", sub: s, on_edit: move |id| dialog.set(Some(Some(id))) }
                        }
                    }
                }
            }
        }

        if let Some(id) = dialog() {
            SubscriptionDialog { id, on_close: move |_| dialog.set(None) }
        }
    }
}

#[component]
fn SubRow(sub: Subscription, on_edit: EventHandler<u64>) -> Element {
    let store = use_store();
    let today = (store.today)();
    let data = store.data.read();
    let category = data.category(sub.category_id).map(|c| (c.name.clone(), c.color_slot));
    let card = sub
        .account
        .and_then(|a| data.card(a))
        .map(|c| c.name.clone())
        .or_else(|| sub.debit.and_then(|a| data.debit_account(a)).map(|a| a.name.clone()));
    drop(data);
    let cur = PESO;
    let (cat_name, slot) = category.unwrap_or(("Other".into(), None));
    let paid_with = card.unwrap_or_else(|| "cash".into());
    let when = if sub.paused {
        "Paused".to_string()
    } else {
        match sub.next_charge(today) {
            Some(d) if d == today => "Charged today".to_string(),
            Some(d) => format!("Next charge {}", d.format("%b %-d")),
            None => String::new(),
        }
    };
    let id = sub.id;
    rsx! {
        li {
            button {
                class: if sub.paused { "tx-row sub-row paused" } else { "tx-row sub-row" },
                "aria-label": "Edit {sub.name}",
                onclick: move |_| on_edit.call(id),
                span { class: "swatch {slot_class(slot)}" }
                // Name and price share the first line; the details and the
                // next charge sit under them, so neither gets squeezed.
                span { class: "sub-body",
                    span { class: "tx-title", "{sub.name}" }
                    span { class: "tx-amount", "{cur.format(sub.amount)}" }
                    span { class: "tx-meta sub-meta",
                        span { "Monthly on the {ordinal(sub.billing_day)}" }
                        span { "{paid_with}" }
                        span { "{cat_name}" }
                    }
                    span { class: if sub.paused { "tag sub-next" } else { "sub-next" }, "{when}" }
                }
                span { class: "tx-edit", Svg { icon: Icon::Pencil, size: 16 } }
            }
        }
    }
}

#[component]
fn SubscriptionDialog(id: Option<u64>, on_close: EventHandler<()>) -> Element {
    let store = use_store();
    let today = (store.today)();
    let existing = id.and_then(|id| store.data.peek().subscription(id).cloned());
    let mut name = use_signal(|| existing.as_ref().map(|s| s.name.clone()).unwrap_or_default());
    let mut amount = use_signal(|| existing.as_ref().map(|s| cents_to_input(s.amount)).unwrap_or_default());
    let mut day = use_signal(|| existing.as_ref().map(|s| s.billing_day).unwrap_or(today.day() as u8));
    let mut category = use_signal(|| existing.as_ref().map(|s| s.category_id).unwrap_or(0));
    let mut account = use_signal(|| existing.as_ref().and_then(|s| s.account));
    let mut debit = use_signal(|| existing.as_ref().and_then(|s| s.debit));
    let mut charge_this_month = use_signal(|| true);
    let mut error = use_signal(|| None::<String>);
    let data = store.data.read();
    let categories = data.categories.clone();
    let cards = data.cards.clone();
    let debits: Vec<(u64, String)> = data.debit_accounts.iter().map(|a| (a.id, a.name.clone())).collect();
    drop(data);
    let cur = PESO;
    let paused = existing.as_ref().is_some_and(|s| s.paused);
    let sub_name = existing.as_ref().map(|s| s.name.clone()).unwrap_or_default();
    // For a new subscription whose billing day has already come this month:
    // ask whether this month's charge should be recorded too.
    let this_month_date = YearMonth::of(today).day(day() as u32);
    let ask_this_month = existing.is_none() && this_month_date <= today;

    let mut submit = move || {
        let cents = match parse_amount(&amount()) {
            Ok(c) if c > 0 => c,
            Ok(_) => return error.set(Some("Enter how much it costs each month.".into())),
            Err(e) => return error.set(Some(e.to_string())),
        };
        if category() == 0 {
            return error.set(Some("Choose a category.".into()));
        }
        let start = match &existing {
            Some(s) => s.start,
            None if ask_this_month && charge_this_month() => YearMonth::of(today).first_day(),
            None if ask_this_month => today.succ_opt().unwrap_or(today),
            None => today,
        };
        let input = SubscriptionInput {
            name: name(),
            amount: cents,
            billing_day: day(),
            category_id: category(),
            account: account(),
            debit: debit(),
            start,
        };
        let mut result = Ok(());
        let mut charged = Vec::new();
        store.update(|d| {
            result = match id {
                Some(id) => d.update_subscription(id, input),
                None => d.add_subscription(input).map(|_| ()),
            };
            if result.is_ok() {
                charged = d.sync_subscriptions(today);
            }
        });
        match result {
            Ok(()) => {
                on_close.call(());
                let msg = if !charged.is_empty() {
                    subscription_message(&charged)
                } else if id.is_some() {
                    "Subscription updated. Changes apply from the next charge.".to_string()
                } else {
                    "Subscription added.".to_string()
                };
                store.notify(msg, None);
            }
            Err(e) => error.set(Some(e.to_string())),
        }
    };

    rsx! {
        Modal {
            title: if id.is_some() { "Edit subscription".to_string() } else { "Add subscription".to_string() },
            on_close: move |_| on_close.call(()),
            form {
                class: "tx-form",
                onsubmit: move |e| {
                    e.prevent_default();
                    submit();
                },
                div { class: "field-row",
                    label { class: "field grow",
                        span { class: "field-label", "Name" }
                        input {
                            r#type: "text",
                            placeholder: "e.g. Netflix, Spotify, Globe plan",
                            maxlength: "40",
                            value: "{name}",
                            onmounted: move |e| async move { let _ = e.set_focus(true).await; },
                            oninput: move |e| { name.set(e.value()); error.set(None); },
                        }
                    }
                    label { class: "field amount-field",
                        span { class: "field-label", "Monthly price" }
                        div { class: "amount-input",
                            span { class: "currency-symbol", "{cur.symbol}" }
                            input { r#type: "text", inputmode: "decimal", placeholder: "0.00", value: "{amount}",
                                oninput: move |e| { amount.set(e.value()); error.set(None); } }
                        }
                    }
                }
                label { class: "field",
                    span { class: "field-label", "Billed on" }
                    select {
                        value: "{day}",
                        onchange: move |e| if let Ok(v) = e.value().parse() { day.set(v) },
                        for d in 1..=31u8 {
                            option { value: "{d}", selected: d == day(), "{ordinal(d)} of each month" }
                        }
                    }
                    if day() > 28 {
                        span { class: "field-hint", "In shorter months it's charged on the last day." }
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
                fieldset { class: "field",
                    legend { class: "field-label", "Paid with" }
                    div { class: "chips",
                        button {
                            r#type: "button",
                            class: if account().is_none() && debit().is_none() { "chip on" } else { "chip" },
                            "aria-pressed": "{account().is_none() && debit().is_none()}",
                            onclick: move |_| { account.set(None); debit.set(None); },
                            "Cash"
                        }
                        {debits.iter().map(|(did, dname)| {
                            let did = *did;
                            let on = account().is_none() && debit() == Some(did);
                            rsx! {
                                button {
                                    key: "d{did}",
                                    r#type: "button",
                                    class: if on { "chip on" } else { "chip" },
                                    "aria-pressed": "{on}",
                                    onclick: move |_| { account.set(None); debit.set(Some(did)); },
                                    Svg { icon: Icon::Wallet, size: 15 }
                                    "{dname}"
                                }
                            }
                        })}
                        {cards.iter().map(|c| {
                            let cid = c.id;
                            let on = account() == Some(cid);
                            rsx! {
                                button {
                                    key: "{cid}",
                                    r#type: "button",
                                    class: if on { "chip on" } else { "chip" },
                                    "aria-pressed": "{on}",
                                    onclick: move |_| { account.set(Some(cid)); debit.set(None); },
                                    Svg { icon: Icon::Card, size: 15 }
                                    "{c.name}"
                                }
                            }
                        })}
                    }
                    if cards.is_empty() {
                        span { class: "field-hint",
                            "Billed to a credit card? "
                            button { r#type: "button", class: "btn link", onclick: move |_| { on_close.call(()); store.go(Page::Accounts); }, "Add the card first" }
                        }
                    }
                }
                if ask_this_month {
                    label { class: "check",
                        input {
                            r#type: "checkbox",
                            checked: charge_this_month(),
                            onchange: move |e| charge_this_month.set(e.checked()),
                        }
                        span {
                            "Add this month's charge ({this_month_date.format(\"%b %-d\")}) to my expenses"
                            span { class: "field-hint block", "Turn this off if you've already recorded it." }
                        }
                    }
                }
                if let Some(msg) = error() {
                    p { class: "form-error", role: "alert", Svg { icon: Icon::Alert, size: 16 } "{msg}" }
                }
                div { class: "dialog-actions",
                    if let Some(sid) = id {
                        button {
                            r#type: "button",
                            class: "btn ghost danger-text push-left",
                            onclick: move |_| {
                                on_close.call(());
                                store.ask(
                                    &format!("Remove {sub_name}?"),
                                    "Runway stops adding its charges. Charges already recorded stay in your expenses.",
                                    "Remove subscription",
                                    ConfirmAction::DeleteSubscription(sid),
                                );
                            },
                            Svg { icon: Icon::Trash, size: 16 }
                            "Remove"
                        }
                        button {
                            r#type: "button",
                            class: "btn ghost",
                            onclick: move |_| {
                                let mut charged = Vec::new();
                                store.update(|d| {
                                    let _ = d.set_subscription_paused(sid, !paused, today);
                                    charged = d.sync_subscriptions(today);
                                });
                                on_close.call(());
                                let msg = if !charged.is_empty() {
                                    subscription_message(&charged)
                                } else if paused {
                                    "Subscription resumed. Its next charge is added on the billing day.".to_string()
                                } else {
                                    "Subscription paused. No new charges will be added.".to_string()
                                };
                                store.notify(msg, None);
                            },
                            if paused { "Resume" } else { "Pause" }
                        }
                    }
                    button { r#type: "button", class: "btn ghost", onclick: move |_| on_close.call(()), "Cancel" }
                    button { r#type: "submit", class: "btn primary", if id.is_some() { "Save changes" } else { "Add subscription" } }
                }
            }
        }
    }
}
