use dioxus::prelude::*;
use finance_core::{MonthSummary, MonthTiming, PESO, Pace, TxKind, pace_sentence};

use crate::components::charts::{ChartCard, DailyBars, PaceLine, Part, SegmentedBar, slot_class};
use crate::components::icons::{Icon, Svg};
use crate::components::widgets::MonthSwitcher;
use crate::pages::transactions::TxRow;
use crate::store::{Editor, Page, use_store};

/// Categories beyond this many fold into one "Everything else" block.
const MAX_PARTS: usize = 6;

#[component]
pub fn Overview() -> Element {
    let store = use_store();
    let mut editor = store.editor;
    let summary = use_memo(move || {
        MonthSummary::compute(&store.data.read(), (store.month)(), (store.today)())
    });
    let s = summary.read();
    let cur = PESO;

    let recent: Vec<_> = {
        let data = store.data.read();
        let mut v: Vec<_> = data
            .transactions
            .iter()
            .filter(|t| s.month.contains(t.date))
            .cloned()
            .collect();
        v.sort_by(|a, b| b.date.cmp(&a.date).then(b.id.cmp(&a.id)));
        v.truncate(6);
        v
    };

    // Where it went: the biggest categories, then everything else together.
    let mut parts: Vec<Part> = s
        .by_category
        .iter()
        .filter(|c| c.spent > 0)
        .map(|c| Part {
            name: c.name.clone(),
            amount: c.spent,
            slot: c.color_slot,
        })
        .collect();
    if parts.len() > MAX_PARTS {
        let rest: i64 = parts.drain(MAX_PARTS - 1..).map(|p| p.amount).sum();
        parts.push(Part {
            name: "Everything else".into(),
            amount: rest,
            slot: None,
        });
    }

    let day_labels: Vec<String> = (1..=s.days())
        .map(|d| s.month.day(d).format("%a, %b %-d").to_string())
        .collect();
    let today_index = match s.timing {
        MonthTiming::Current { today } => Some(today as usize - 1),
        _ => None,
    };
    let shown = s.elapsed_days() as usize;
    let allowance_ref = s.planned_daily();
    let day_to_day = s.day_to_day();
    let has_one_offs = s.large_spent() > 0;
    let has_spending = s.expense_count > 0;
    let cumulative = s.cumulative();
    let even_pace = s.even_pace();

    rsx! {
        div { class: "page",
            header { class: "page-head",
                MonthSwitcher {}
            }

            Hero { summary: s.clone() }

            dl { class: "figures",
                Figure { label: "Income", value: cur.format_whole(s.income()),
                    note: if s.extra_income > 0 { format!("Includes {} extra", cur.format_whole(s.extra_income)) } else { "Take-home pay".to_string() } }
                Figure { label: "Spent", value: cur.format_whole(s.spent),
                    note: format!("{} purchases", s.expense_count) }
                Figure { label: if matches!(s.timing, MonthTiming::Past) { "Kept" } else { "Kept so far" }, value: cur.format_whole(s.net()),
                    note: format!("Goal {}", cur.format_whole(s.savings_target())), negative: s.net() < 0 }
                if matches!(s.timing, MonthTiming::Current { .. }) {
                    Figure { label: "By month end", value: cur.format_whole(s.projected_spend()),
                        note: format!("Plan {}", cur.format_whole(s.spendable())), negative: s.projected_spend() > s.spendable() && has_spending }
                } else {
                    Figure { label: "Savings rate", value: format!("{:.0}%", s.savings_rate() * 100.0),
                        note: format!("Goal {}%", s.savings_goal_pct), negative: s.savings_rate() < 0.0 }
                }
            }

            div { class: "board",
                ChartCard {
                    class: "span-8",
                    title: "Daily spending",
                    subtitle: match (allowance_ref > 0, has_one_offs) {
                        (true, true) => "Days above the dashed line went over your daily plan. One-off payments like rent are left out.".to_string(),
                        (true, false) => "Days above the dashed line went over your daily plan.".to_string(),
                        _ => String::new(),
                    },
                    legend: rsx! {
                        div { class: "legend",
                            span { class: "key", span { class: "swatch col-key" } "Within daily plan" }
                            span { class: "key", span { class: "swatch col-key over" } "Over daily plan" }
                        }
                    },
                    table: rsx! {
                        table { class: "data-table",
                            thead { tr { th { "Day" } th { class: "num", "Spent" } } }
                            tbody {
                                {day_to_day.iter().enumerate().take(shown).filter(|(_, v)| **v > 0).map(|(i, v)| rsx! {
                                    tr { key: "{i}", td { "{day_labels[i]}" } td { class: "num", "{cur.format(*v)}" } }
                                })}
                            }
                        }
                    },
                    if has_spending {
                        DailyBars { values: day_to_day.clone(), shown, allowance: allowance_ref, day_labels: day_labels.clone(), today: today_index }
                    } else {
                        EmptyChart { text: "Your daily spending shows up here once you add an expense." }
                    }
                }

                ChartCard {
                    class: "span-4",
                    title: "Where it went",
                    table: rsx! { CategoryTable { summary: s.clone() } },
                    if has_spending {
                        SegmentedBar { parts: parts.clone() }
                        ul { class: "cat-legend",
                            {parts.iter().enumerate().map(|(i, p)| {
                                let swatch = slot_class(p.slot);
                                let share = p.amount as f64 / s.spent.max(1) as f64 * 100.0;
                                rsx! {
                                    li { key: "{i}",
                                        span { class: "swatch {swatch}" }
                                        span { class: "cat-name", "{p.name}" }
                                        span { class: "cat-share", "{share:.0}%" }
                                        span { class: "cat-amount", "{cur.format_whole(p.amount)}" }
                                    }
                                }
                            })}
                        }
                    } else {
                        EmptyChart { text: "Categories fill this bar as you spend." }
                    }
                }

                ChartCard {
                    class: "span-7",
                    title: "Spending against plan",
                    subtitle: "Running total against an even pace. Big one-off payments like rent count on the day you pay them.",
                    table: rsx! {
                        table { class: "data-table",
                            thead { tr { th { "Day" } th { class: "num", "Spent so far" } th { class: "num", "Even pace" } } }
                            tbody {
                                {cumulative.iter().enumerate().map(|(i, v)| {
                                    let even = even_pace[i];
                                    rsx! { tr { key: "{i}", td { "{i + 1}" } td { class: "num", "{cur.format_whole(*v)}" } td { class: "num", "{cur.format_whole(even)}" } } }
                                })}
                            }
                        }
                    },
                    if shown > 0 {
                        PaceLine { cumulative: cumulative.clone(), pace: even_pace.clone(), days: s.days(), plan: s.spendable(), projected: s.projected_spend() }
                    } else {
                        EmptyChart { text: "This month hasn't started yet." }
                    }
                }

                section { class: "panel span-5",
                    header { class: "panel-head",
                        h2 { class: "panel-title", "Recent activity" }
                        button { class: "btn link", onclick: move |_| store.go(Page::Transactions), "All transactions" }
                    }
                    if recent.is_empty() {
                        div { class: "empty",
                            p { "Nothing recorded for {s.month.label()} yet." }
                            button { class: "btn primary", onclick: move |_| editor.set(Some(Editor::New(TxKind::Expense))), "Add your first expense" }
                        }
                    } else {
                        ul { class: "tx-list",
                            {recent.into_iter().map(|t| rsx! { TxRow { key: "{t.id}", tx: t.clone(), show_date: true } })}
                        }
                    }
                }

            }
        }
    }
}

#[component]
fn Figure(label: String, value: String, note: String, #[props(default)] negative: bool) -> Element {
    rsx! {
        div { class: if negative { "figure negative" } else { "figure" },
            dt { "{label}" }
            dd {
                span { class: "figure-value", "{value}" }
                span { class: "figure-note", "{note}" }
            }
        }
    }
}

#[component]
fn EmptyChart(text: String) -> Element {
    rsx! { div { class: "empty-chart", p { "{text}" } } }
}

#[component]
pub fn CategoryTable(summary: MonthSummary) -> Element {
    let cur = PESO;
    rsx! {
        table { class: "data-table",
            thead { tr { th { "Category" } th { class: "num", "Spent" } th { class: "num", "Budget" } th { class: "num", "Share" } } }
            tbody {
                {summary.by_category.iter().map(|c| {
                    let share = c.spent as f64 / summary.spent.max(1) as f64 * 100.0;
                    let budget = if c.budget > 0 { cur.format_whole(c.budget) } else { "None".to_string() };
                    rsx! {
                        tr { key: "{c.category_id}",
                            td { "{c.name}" }
                            td { class: "num", "{cur.format(c.spent)}" }
                            td { class: "num", "{budget}" }
                            td { class: "num", "{share:.0}%" }
                        }
                    }
                })}
            }
        }
    }
}

/// The month-pace strip: how much of the plan is gone vs how much of the month is gone.
#[component]
fn Hero(summary: MonthSummary) -> Element {
    let cur = PESO;
    let s = &summary;
    let sentence = pace_sentence(s, cur);
    let (spent_frac, month_frac) = s.progress();
    let fill = (spent_frac * 100.0).clamp(0.0, 100.0);
    let marker = (month_frac * 100.0).clamp(0.0, 100.0);
    let pace = s.pace();
    let state = match pace {
        Pace::Overspent => "overspent",
        Pace::Over => "over",
        _ => "ok",
    };
    let state_label = match pace {
        Pace::Overspent => "Over plan",
        Pace::Over => "Ahead of pace",
        Pace::OnTrack => "On pace",
        Pace::Under => "Under pace",
    };
    let no_plan = s.spendable() <= 0;

    let (kicker, figure, note, negative) = match s.timing {
        MonthTiming::Current { .. } => {
            let left = s.left_today();
            if no_plan {
                (
                    "Left to spend today".to_string(),
                    "No plan yet".to_string(),
                    "Add your take-home pay in Settings to get a daily allowance.".to_string(),
                    false,
                )
            } else if left >= 0 {
                (
                    "Left to spend today".to_string(),
                    cur.format_whole(left),
                    if s.upcoming_total() > 0 {
                        format!(
                            "Daily allowance {} for the {} days still to go, after setting aside {} for subscriptions and installments due later",
                            cur.format_whole(s.daily_allowance()),
                            s.days_left(),
                            cur.format_whole(s.upcoming_total())
                        )
                    } else {
                        format!(
                            "Daily allowance {} for the {} days still to go",
                            cur.format_whole(s.daily_allowance()),
                            s.days_left()
                        )
                    },
                    false,
                )
            } else {
                (
                    "Over today's allowance".to_string(),
                    cur.format_whole(-left),
                    "Spend nothing more today and tomorrow's allowance stays on plan.".to_string(),
                    true,
                )
            }
        }
        MonthTiming::Past => (
            if s.net() >= 0 {
                format!("Kept from {}", s.month.name())
            } else {
                format!("Short in {}", s.month.name())
            },
            cur.format_whole(s.net().abs()),
            format!(
                "Spent {} of {} income",
                cur.format_whole(s.spent),
                cur.format_whole(s.income())
            ),
            s.net() < 0,
        ),
        MonthTiming::Future => (
            s.month.label(),
            cur.format_whole(s.spendable()),
            "Planned spending for the month".to_string(),
            false,
        ),
    };
    let day_label = match s.timing {
        MonthTiming::Current { today } => format!("Day {today} of {}", s.days()),
        MonthTiming::Past => "Month ended".to_string(),
        MonthTiming::Future => "Not started".to_string(),
    };
    let spent_line = format!(
        "{} spent of {}",
        cur.format_whole(s.spent),
        cur.format_whole(s.spendable())
    );
    let left_line = if s.remaining() >= 0 {
        format!("{} left in plan", cur.format_whole(s.remaining()))
    } else {
        format!("{} over plan", cur.format_whole(-s.remaining()))
    };

    rsx! {
        section { class: "hero", "aria-label": "Month at a glance",
            div { class: "hero-figure-block",
                p { class: "hero-kicker", "{kicker}" }
                p { class: if negative { "hero-figure negative" } else { "hero-figure" }, "{figure}" }
                p { class: "hero-note", "{note}" }
            }
            if !no_plan {
                div { class: "pace",
                    div { class: "pace-top",
                        span { class: "pace-state {state}",
                            Svg { icon: if state == "ok" { Icon::Check } else { Icon::Alert }, size: 16 }
                            "{state_label}"
                        }
                        span { class: "pace-day", "{day_label}" }
                    }
                    div {
                        class: "pace-track {state}",
                        role: "meter",
                        "aria-valuemin": "0",
                        "aria-valuemax": "100",
                        "aria-valuenow": "{fill:.0}",
                        "aria-label": "Share of monthly plan spent",
                        div { class: "pace-fill", style: "width: {fill}%" }
                        if matches!(s.timing, MonthTiming::Current { .. }) {
                            div { class: "pace-marker", style: "left: {marker}%", title: "Where your plan expects spending to be today" }
                        }
                    }
                    div { class: "pace-foot",
                        span { "{spent_line}" }
                        span { "{left_line}" }
                    }
                    p { class: "pace-sentence", "{sentence}" }
                }
            }
        }
    }
}
