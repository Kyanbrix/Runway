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
                section { class: "panel span-7",
                    header { class: "panel-head", h2 { class: "panel-title", "For this month" } }
                    div { class: "insight-list",
                        {insights.iter().enumerate().map(|(i, ins)| rsx! { InsightItem { key: "{i}", insight: ins.clone() } })}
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
