//! First-run setup: take-home pay and savings goal, then a starter
//! budget so the first screen already has a plan.

use dioxus::prelude::*;
use finance_core::{PESO, YearMonth, parse_amount, sample_data, split_income, suggest_budgets};

use crate::store::use_store;

#[component]
pub fn Onboarding() -> Element {
    let store = use_store();
    let mut salary = use_signal(String::new);
    let mut goal = use_signal(|| 20u8);
    let mut error = use_signal(|| None::<String>);

    let cur = PESO;
    let preview = parse_amount(&salary())
        .ok()
        .filter(|v| *v > 0)
        .map(|v| (v, split_income(v, goal())));
    let days = YearMonth::of((store.today)()).days() as i64;

    let mut start = move |_: ()| {
        let cents = match parse_amount(&salary()) {
            Ok(v) if v > 0 => v,
            Ok(_) => return error.set(Some("Enter your monthly take-home pay.".into())),
            Err(e) => return error.set(Some(e.to_string())),
        };
        let month = (store.month)();
        store.update(|d| {
            d.settings.salary = cents;
            d.settings.savings_goal_pct = goal();
            d.settings.onboarded = true;
            for (id, amount) in suggest_budgets(d, month) {
                if let Some(c) = d.categories.iter_mut().find(|c| c.id == id) {
                    c.budget = amount;
                }
            }
        });
        store.notify("Your plan is ready. Add expenses as you spend.", None);
    };

    let try_sample = move |_| {
        let today = (store.today)();
        store.replace(sample_data(today));
    };

    rsx! {
        main { class: "onboarding",
            div { class: "onboarding-card",
                p { class: "wordmark", "Runway" }
                h1 { "See where your pay goes, and how long it will last." }
                p { class: "lede",
                    "Tell Runway what you take home each month. It works out a daily allowance, warns you early when spending runs ahead, and suggests where to cut back."
                }
                form {
                    class: "onboarding-form",
                    onsubmit: move |e| {
                        e.prevent_default();
                        start(());
                    },
                    div { class: "field-row",
                        label { class: "field grow",
                            span { class: "field-label", "Monthly take-home pay" }
                            div { class: "amount-input",
                                span { class: "currency-symbol", "{cur.symbol}" }
                                input {
                                    r#type: "text",
                                    inputmode: "decimal",
                                    placeholder: "0.00",
                                    value: "{salary}",
                                    "aria-invalid": "{error().is_some()}",
                                    onmounted: move |e| async move { let _ = e.set_focus(true).await; },
                                    oninput: move |e| {
                                        salary.set(e.value());
                                        error.set(None);
                                    },
                                }
                            }
                        }
                    }
                    label { class: "field",
                        span { class: "field-label", "Save {goal}% of it each month" }
                        input {
                            r#type: "range",
                            min: "0",
                            max: "60",
                            step: "5",
                            value: "{goal}",
                            oninput: move |e| if let Ok(v) = e.value().parse() { goal.set(v) },
                        }
                    }
                    if let Some((pay, split)) = preview {
                        div { class: "plan-preview", "aria-live": "polite",
                            div { span { "Needs" } strong { "{cur.format_whole(split.needs)}" } }
                            div { span { "Wants" } strong { "{cur.format_whole(split.wants)}" } }
                            div { span { "Savings" } strong { "{cur.format_whole(split.savings)}" } }
                            div { span { "Per day" } strong { "{cur.format_whole((pay - split.savings) / days)}" } }
                        }
                    }
                    if let Some(msg) = error() {
                        p { class: "form-error", role: "alert", "{msg}" }
                    }
                    div { class: "button-row",
                        button { r#type: "submit", class: "btn primary large", "Create my plan" }
                        button { r#type: "button", class: "btn ghost", onclick: try_sample, "Explore with sample data" }
                    }
                }
            }
        }
    }
}
