use dioxus::prelude::*;
use finance_core::{PESO, MonthSummary, YearMonth, generate_insights, month_totals};

use crate::components::charts::{ChartCard, TrendColumns};
use crate::components::icons::{Icon, Svg};
use crate::components::widgets::{InsightItem, MonthSwitcher};
use crate::store::use_store;

#[component]
pub fn Suggestions() -> Element {
    let store = use_store();
    let cur = PESO;
    let month = (store.month)();
    let today = (store.today)();
    let data = store.data.read();

    let summary = MonthSummary::compute(&data, month, today);
    let prev = MonthSummary::compute(&data, month.prev(), today);
    let insights = generate_insights(&data, &summary, Some(&prev));

    let months = month.trailing(6);
    let totals = month_totals(&data, &months);
    let labels: Vec<String> = months.iter().map(|m| m.short_name().to_string()).collect();
    let income: Vec<i64> = totals.iter().map(|t| t.income).collect();
    let spent: Vec<i64> = totals.iter().map(|t| t.spent).collect();
    let has_trend = spent.iter().any(|v| *v > 0);

    // Emergency fund: 3 to 6 months of typical spending, from full months with data.
    let history: Vec<i64> = month_totals(&data, &YearMonth::of(today).prev().trailing(3))
        .iter()
        .map(|t| t.spent)
        .filter(|v| *v > 0)
        .collect();
    let typical = if history.is_empty() {
        summary.projected_spend()
    } else {
        history.iter().sum::<i64>() / history.len() as i64
    };
    let monthly_saving = summary.savings_target();
    let months_to_fund = if monthly_saving > 0 {
        (typical * 3 + monthly_saving - 1) / monthly_saving
    } else {
        0
    };
    let think_threshold = data.settings.salary / 20;
    drop(data);

    rsx! {
        div { class: "page",
            header { class: "page-head",
                MonthSwitcher {}
            }
            h1 { class: "page-title", "Suggestions" }
            p { class: "page-lede",
                "Based on what you've logged for {month.label()}. They update every time you add a transaction."
            }

            div { class: "board",
                div { class: "span-7 stack",
                    if month == YearMonth::of(today) {
                        AiPanel {}
                    }
                    section { class: "panel",
                        header { class: "panel-head", h2 { class: "panel-title", "For this month" } }
                        div { class: "insight-list",
                            {insights.iter().enumerate().map(|(i, ins)| rsx! { InsightItem { key: "{i}", insight: ins.clone() } })}
                        }
                    }
                }

                div { class: "span-5 stack",
                    section { class: "panel",
                        header { class: "panel-head", h2 { class: "panel-title", "Safety net" } }
                        if typical > 0 {
                            p { class: "big-line", "{cur.format_whole(typical * 3)} to {cur.format_whole(typical * 6)}" }
                            p { class: "muted",
                                "An emergency fund of three to six months of your typical spending ({cur.format_whole(typical)} a month) covers a job loss or a big repair without a loan."
                            }
                            if months_to_fund > 0 {
                                p { class: "muted",
                                    "Saving {cur.format_whole(monthly_saving)} a month reaches the first target in about {months_to_fund} months."
                                }
                            }
                        } else {
                            p { class: "muted", "Log a month of spending and this shows how big your emergency fund should be." }
                        }
                    }
                    section { class: "panel",
                        header { class: "panel-head", h2 { class: "panel-title", "Habits that keep you out of debt" } }
                        ul { class: "habits",
                            li {
                                Svg { icon: Icon::Check, size: 16 }
                                div {
                                    strong { "Pay yourself first. " }
                                    "Move your savings out on payday, then live on what's left."
                                }
                            }
                            li {
                                Svg { icon: Icon::Check, size: 16 }
                                div {
                                    strong { "Wait a day on big wants. " }
                                    if think_threshold > 0 {
                                        "Anything over {cur.format_whole(think_threshold)} (5% of your pay) waits 24 hours. Most impulse buys don't survive it."
                                    } else {
                                        "Wait 24 hours before any unplanned purchase. Most impulse buys don't survive it."
                                    }
                                }
                            }
                            li {
                                Svg { icon: Icon::Check, size: 16 }
                                div {
                                    strong { "Clear credit cards in full. " }
                                    "Card interest turns a small overspend into months of payments."
                                }
                            }
                            li {
                                Svg { icon: Icon::Check, size: 16 }
                                div {
                                    strong { "Review subscriptions monthly. " }
                                    "Cancel anything you didn't use in the last 30 days."
                                }
                            }
                        }
                    }
                }

                ChartCard {
                    class: "span-12",
                    title: "Income and spending, last six months",
                    subtitle: "Spending columns taller than income mean money came from savings or credit.",
                    legend: rsx! {
                        div { class: "legend",
                            span { class: "key", span { class: "swatch series-1" } "Income" }
                            span { class: "key", span { class: "swatch series-2" } "Spent" }
                        }
                    },
                    table: rsx! {
                        table { class: "data-table",
                            thead { tr { th { "Month" } th { class: "num", "Income" } th { class: "num", "Spent" } th { class: "num", "Kept" } } }
                            tbody {
                                {totals.iter().map(|t| rsx! {
                                    tr { key: "{t.month.label()}",
                                        td { "{t.month.label()}" }
                                        td { class: "num", "{cur.format_whole(t.income)}" }
                                        td { class: "num", "{cur.format_whole(t.spent)}" }
                                        td { class: "num", "{cur.format_whole(t.income - t.spent)}" }
                                    }
                                })}
                            }
                        }
                    },
                    if has_trend {
                        TrendColumns { labels, income, spent }
                    } else {
                        div { class: "empty-chart", p { "Your monthly history builds up here." } }
                    }
                }
            }
        }
    }
}

/// An on-demand review of the current month by an AI model.
#[component]
fn AiPanel() -> Element {
    let store = use_store();
    let mut status = store.ai_status;
    let mut checked = use_signal(|| status.peek().is_some());
    use_hook(move || {
        spawn(async move {
            if status.peek().is_none() {
                status.set(crate::bridge::ai_status().await);
            }
            checked.set(true);
        })
    });
    let today = (store.today)();
    let busy = (store.ai_busy)();
    let error = (store.ai_error)();
    let data = store.data.read();
    let review = data.ai_review.clone().filter(|r| r.month == YearMonth::of(today));
    let insights: Vec<_> = review
        .as_ref()
        .map(|r| r.suggestions.iter().map(|s| s.to_insight(&data)).collect())
        .unwrap_or_default();
    drop(data);
    let in_app = crate::bridge::in_tauri();

    rsx! {
        section { class: "panel ai-panel", "aria-busy": "{busy}",
            header { class: "panel-head",
                div {
                    h2 { class: "panel-title", Svg { icon: Icon::Sparkle, size: 18 } "AI review" }
                    p { class: "panel-sub",
                        if let Some(r) = &review {
                            "Reviewed {r.created.format(\"%b %-d\")} by {r.model}. Refresh after you've logged more."
                        } else {
                            "A second opinion on this month that weighs your bills, budget and goals together."
                        }
                    }
                }
                if in_app && status().is_some_and(|s| s.configured) {
                    button {
                        class: if review.is_some() { "btn ghost" } else { "btn primary" },
                        disabled: busy,
                        onclick: move |_| store.request_ai_review(),
                        if busy {
                            "Reviewing…"
                        } else if review.is_some() {
                            "Refresh"
                        } else {
                            "Review my month"
                        }
                    }
                }
            }
            if busy {
                p { class: "ai-working", role: "status",
                    span { class: "spinner", "aria-hidden": "true" }
                    "Reading your month. This takes up to a minute."
                }
            }
            if let Some(msg) = error {
                p { class: "form-error", role: "alert", Svg { icon: Icon::Alert, size: 16 } "{msg}" }
            }
            if let Some(r) = &review {
                p { class: "ai-summary", "{r.summary}" }
                div { class: "insight-list",
                    {insights.iter().enumerate().map(|(i, ins)| rsx! { InsightItem { key: "ai{i}", insight: ins.clone() } })}
                }
            } else if !in_app {
                p { class: "muted", "AI review works in the desktop app, which keeps your API key." }
            } else if !checked() {
                p { class: "muted", "Checking…" }
            } else if let Some(s) = status().filter(|s| !s.configured) {
                p { class: "muted",
                    "Add a line OPENAI_API_KEY=your-key to "
                    code { "{s.key_file}" }
                    ", then reopen Runway."
                }
            } else if !busy {
                p { class: "muted",
                    "Sends your monthly totals, card, debit, goal and subscription figures to OpenAI. Transaction notes stay on this computer. Each review costs about one or two US cents."
                }
            }
        }
    }
}
