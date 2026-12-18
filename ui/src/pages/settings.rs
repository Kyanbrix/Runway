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
                store.notify("Take-home pay updated.", None);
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

            section { class: "panel settings-group",
                h2 { class: "panel-title", "Your data" }
                p { class: "muted",
                    "Everything stays on this computer. Nothing is sent anywhere."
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
