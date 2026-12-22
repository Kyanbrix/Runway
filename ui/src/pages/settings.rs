use dioxus::prelude::*;
use finance_core::{PESO, ThemePref, cents_to_input, parse_amount};

use crate::bridge;
use crate::components::icons::{Icon, Svg};
use crate::store::{ConfirmAction, use_store};

#[component]
pub fn Settings() -> Element {
    let store = use_store();
    let settings = store.data.read().settings.clone();
    let mut salary = use_signal(|| {
        if settings.salary > 0 {
            cents_to_input(settings.salary)
        } else {
            String::new()
        }
    });
    let mut salary_error = use_signal(|| None::<String>);
    let location = use_resource(|| async { bridge::data_location().await });
    let cur = PESO;
    let goal = settings.savings_goal_pct;
    let goal_amount = cur.format_whole(settings.salary * goal as i64 / 100);

    let mut save_salary = move || match parse_amount(&salary()) {
        Ok(v) => {
            salary_error.set(None);
            if v != store.data.peek().settings.salary {
                store.update(|d| d.settings.salary = v);
                store.notify("Take-home pay updated.");
            }
        }
        Err(e) => salary_error.set(Some(e.to_string())),
    };

    rsx! {
        div { class: "page narrow",
            h1 { class: "page-title", "Settings" }

            section { class: "panel settings-group",
                h2 { class: "panel-title", "Income and goals" }
                label { class: "field",
                    span { class: "field-label", "Monthly take-home pay" }
                    div { class: "amount-input compact",
                        span { class: "currency-symbol", "{cur.symbol}" }
                        input {
                            r#type: "text",
                            inputmode: "decimal",
                            placeholder: "0.00",
                            value: "{salary}",
                            "aria-invalid": "{salary_error().is_some()}",
                            oninput: move |e| salary.set(e.value()),
                            onblur: move |_| save_salary(),
                            onkeydown: move |e| if e.key() == Key::Enter { save_salary() },
                        }
                    }
                    span { class: "field-hint", "What lands in your account after tax. Extra income can be added as transactions." }
                    if let Some(msg) = salary_error() {
                        span { class: "form-error", role: "alert", "{msg}" }
                    }
                }
                label { class: "field",
                    span { class: "field-label", "Savings goal: {goal}% of income ({goal_amount} a month)" }
                    input {
                        r#type: "range",
                        min: "0",
                        max: "60",
                        step: "5",
                        value: "{goal}",
                        oninput: move |e| {
                            if let Ok(v) = e.value().parse::<u8>() {
                                store.update(|d| d.settings.savings_goal_pct = v);
                            }
                        },
                    }
                    span { class: "field-hint", "20% is a common starting point. Your daily allowance is what's left after this is set aside." }
                }
            }

            section { class: "panel settings-group",
                h2 { class: "panel-title", "Appearance" }
                div { class: "segmented", role: "radiogroup", "aria-label": "Theme",
                    {[(ThemePref::System, "Match system", Icon::Monitor), (ThemePref::Light, "Light", Icon::Sun), (ThemePref::Dark, "Dark", Icon::Moon)]
                        .into_iter()
                        .map(|(pref, label, icon)| {
                            let on = settings.theme == pref;
                            rsx! {
                                button {
                                    key: "{label}",
                                    role: "radio",
                                    "aria-checked": "{on}",
                                    class: if on { "seg-opt on" } else { "seg-opt" },
                                    onclick: move |_| store.update(|d| d.settings.theme = pref),
                                    Svg { icon, size: 16 }
                                    "{label}"
                                }
                            }
                        })}
                }
            }

            if (store.reminders_available)() {
                section { class: "panel settings-group",
                    h2 { class: "panel-title", "Reminders" }
                    label { class: "check",
                        input {
                            r#type: "checkbox",
                            checked: settings.sub_reminders,
                            onchange: move |e| store.update(|d| d.settings.sub_reminders = e.checked()),
                        }
                        span {
                            "Remind me 3 days before a subscription renews"
                            span { class: "field-hint block", "A notification at 9:00 AM, with time to cancel what you don't need." }
                        }
                    }
                    if (store.reminders_blocked)() && settings.sub_reminders {
                        p { class: "inline-alert warning",
                            Svg { icon: Icon::Alert, size: 16 }
                            "Notifications are off for Runway. Turn them on in your phone's Settings, under Apps, Runway, Notifications."
                        }
                    }
                }
            }

            section { class: "panel settings-group",
                h2 { class: "panel-title", "Balances" }
                label { class: "check",
                    input {
                        r#type: "checkbox",
                        checked: settings.balances_fixed_from.is_none(),
                        onchange: move |e| {
                            let today = (store.today)();
                            store.update(|d| d.set_balances_fixed(!e.checked(), today));
                        },
                    }
                    span {
                        "Change my balances when I add transactions"
                        span { class: "field-hint block",
                            if settings.balances_fixed_from.is_some() {
                                "Off: your balances only change when you update them or confirm your salary. Transactions still count in your spending, income and yearly totals."
                            } else {
                                "On: new transactions change your balances. Ones dated before you last set a balance don't."
                            }
                        }
                    }
                }
            }

            AccountSection {}

            section { class: "panel settings-group",
                h2 { class: "panel-title", "Your data" }
                p { class: "muted",
                    "Everything is saved on this device and synced to your Runway account. Only AI reviews send figures to OpenAI, and only when you ask for one."
                }
                p { class: "data-path",
                    match &*location.read() {
                        Some(path) => rsx! { code { "{path}" } },
                        None => rsx! { "Finding data folder" },
                    }
                }
                div { class: "button-row",
                    button {
                        class: "btn ghost",
                        onclick: move |_| store.ask(
                            "Replace your data with sample data?",
                            "This swaps everything you've entered for four months of example spending. Use it to explore the app.",
                            "Load sample data",
                            ConfirmAction::LoadSample,
                        ),
                        "Load sample data"
                    }
                    button {
                        class: "btn ghost danger-text",
                        onclick: move |_| store.ask(
                            "Erase all data?",
                            "Every transaction, budget and setting will be deleted. This can't be undone.",
                            "Erase everything",
                            ConfirmAction::EraseAll,
                        ),
                        Svg { icon: Icon::Trash, size: 16 }
                        "Erase all data"
                    }
                }
            }
        }
    }
}

#[component]
fn AccountSection() -> Element {
    let store = use_store();
    let auth = (store.auth)();
    let sync_error = (store.sync_error)();
    rsx! {
        section { class: "panel settings-group",
            h2 { class: "panel-title", "Account" }
            match auth.and_then(|a| a.user) {
                None => rsx! { p { class: "muted", "Accounts work in the desktop and phone apps." } },
                Some(user) => {
                    let who = user.name.clone().or(user.email.clone()).unwrap_or_else(|| "your account".into());
                    let with = match user.provider.as_str() {
                        "google" => "Google",
                        "facebook" => "Facebook",
                        "discord" => "Discord",
                        _ => "email",
                    };
                    rsx! {
                        p { "Signed in as " strong { "{who}" } " with {with}." }
                        if let Some(email) = user.email.filter(|e| Some(e) != user.name.as_ref()) {
                            p { class: "muted", "{email}" }
                        }
                        if let Some(msg) = sync_error {
                            p { class: "form-error", role: "alert", Svg { icon: Icon::Alert, size: 16 } "Couldn't sync: {msg} Your changes are saved on this device." }
                        } else {
                            p { class: "muted", "Synced across your devices. Runway checks for changes whenever you open it." }
                        }
                        div { class: "button-row",
                            button { class: "btn ghost", onclick: move |_| store.sync_now(), "Sync now" }
                            button {
                                class: "btn ghost danger-text",
                                onclick: move |_| store.ask(
                                    "Sign out?",
                                    "Runway removes your data from this device. It stays in your account.",
                                    "Sign out",
                                    ConfirmAction::SignOut,
                                ),
                                "Sign out"
                            }
                        }
                    }
                }
            }
        }
    }
}
