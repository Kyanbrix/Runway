//! Year in spending: a ring of the year's spending by category, the categories
//! ranked underneath, and a sheet of the purchases behind each one.

use chrono::Datelike;
use dioxus::prelude::*;
use finance_core::{PESO, YearMonth, first_year, year_purchases, year_spending};

use crate::components::charts::{ChartCard, Donut, Part, slot_class};
use crate::components::widgets::{Modal, PageHead};
use crate::pages::transactions::TxRow;
use crate::store::use_store;

#[component]
pub fn Year() -> Element {
    let store = use_store();
    let today = (store.today)();
    let this_year = today.year();
    let mut year = use_signal(|| this_year);
    let mut selected = use_signal(|| None::<usize>);
    let mut open = use_signal(|| None::<u64>);
    let mut picking = use_signal(|| false);
    let y = year();
    let (spend, oldest) = {
        let data = store.data.read();
        (year_spending(&data, y, today), first_year(&data, today))
    };
    let cur = PESO;
    let parts: Vec<Part> = spend
        .categories
        .iter()
        .map(|c| Part { name: c.name.clone(), amount: c.spent, slot: c.color_slot })
        .collect();
    let top_share = spend.categories.first().map(|c| spend.share(c.spent)).unwrap_or(1.0).max(f64::EPSILON);
    let ids: Vec<u64> = spend.categories.iter().map(|c| c.category_id).collect();
    let average = spend
        .monthly_average()
        .filter(|_| spend.total > 0)
        .map(|a| format!("Avg {} a month", cur.format_whole(a)))
        .unwrap_or_default();

    let table = rsx! {
        table { class: "data-table",
            thead { tr { th { "Category" } th { class: "num", "Spent" } th { class: "num", "Share" } th { class: "num", "Purchases" } } }
            tbody {
                for c in spend.categories.iter() {
                    tr { key: "{c.category_id}",
                        td { "{c.name}" }
                        td { class: "num", "{cur.format(c.spent)}" }
                        td { class: "num", "{spend.share(c.spent) * 100.0:.1}%" }
                        td { class: "num", "{c.count}" }
                    }
                }
            }
        }
    };

    rsx! {
        div { class: "page",
            if oldest < this_year {
                PageHead {
                    title: "Year in spending",
                    period: "{y}",
                    current: y == this_year,
                    on_pick: move |_| picking.set(true),
                }
            } else {
                h1 { class: "page-title", "Year in spending" }
            }

            ChartCard {
                title: format!("Where it went in {y}"),
                subtitle: if spend.total > 0 { "Tap a category to see its purchases.".to_string() } else { String::new() },
                class: "year-card".to_string(),
                table,
                if spend.total == 0 {
                    div { class: "empty-chart", p { "No spending recorded in {y}." } }
                } else {
                    div { class: "year-layout",
                        Donut {
                            parts: parts.clone(),
                            center_label: "Spent".to_string(),
                            center_value: cur.format(spend.total),
                            center_note: average.clone(),
                            selected,
                            on_pick: move |i: usize| if let Some(id) = ids.get(i) { open.set(Some(*id)) },
                        }
                        ul { class: "year-list",
                            for (i, c) in spend.categories.iter().enumerate() {
                                li { key: "{c.category_id}",
                                    button {
                                        class: if selected() == Some(i) { "year-row on" } else { "year-row" },
                                        onmouseenter: move |_| selected.set(Some(i)),
                                        onmouseleave: move |_| selected.set(None),
                                        onfocus: move |_| selected.set(Some(i)),
                                        onblur: move |_| selected.set(None),
                                        onclick: {
                                            let id = c.category_id;
                                            move |_| open.set(Some(id))
                                        },
                                        span { class: "swatch {slot_class(c.color_slot)}" }
                                        span { class: "year-name", "{c.name}" }
                                        span { class: "year-pct", "{spend.share(c.spent) * 100.0:.1}%" }
                                        span { class: "year-amount", "{cur.format(c.spent)}" }
                                        span { class: "year-bar {slot_class(c.color_slot)}",
                                            span { style: "width: {(spend.share(c.spent) / top_share * 100.0).clamp(1.0, 100.0)}%" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        if picking() {
            Modal { title: "Choose a year", on_close: move |_| picking.set(false),
                div { class: "month-grid",
                    for v in (oldest..=this_year).rev() {
                        button {
                            key: "{v}",
                            r#type: "button",
                            class: if v == y { "month-cell on" } else { "month-cell" },
                            "aria-pressed": "{v == y}",
                            onclick: move |_| { year.set(v); selected.set(None); picking.set(false); },
                            "{v}"
                        }
                    }
                }
            }
        }
        if let Some(id) = open() {
            CategorySheet { key: "{id}-{y}", category_id: id, year: y, on_close: move |_| open.set(None) }
        }
    }
}

/// A category's purchases for the year, by month with each month's total.
#[component]
fn CategorySheet(category_id: u64, year: i32, on_close: EventHandler<()>) -> Element {
    let store = use_store();
    let cur = PESO;
    let (name, purchases) = {
        let data = store.data.read();
        let name = data.category(category_id).map(|c| c.name.clone()).unwrap_or_else(|| "Other".into());
        (name, year_purchases(&data, year, category_id))
    };
    let total: i64 = purchases.iter().map(|t| t.amount).sum();
    let count = purchases.len();
    let noun = if count == 1 { "purchase" } else { "purchases" };
    // Already newest first, so months come out newest first too.
    let mut months: Vec<(YearMonth, Vec<finance_core::Transaction>)> = Vec::new();
    for t in purchases {
        let m = YearMonth::of(t.date);
        match months.last_mut() {
            Some((last, list)) if *last == m => list.push(t),
            _ => months.push((m, vec![t])),
        }
    }
    rsx! {
        Modal { title: name, on_close: move |_| on_close.call(()),
            p { class: "sheet-sub", "{cur.format(total)} in {year} · {count} {noun}" }
            if months.is_empty() {
                p { class: "muted", "Nothing here in {year} any more." }
            }
            div { class: "sheet-months",
                for (m, list) in months.into_iter() {
                    section { key: "{m.label()}", class: "sheet-month",
                        header { class: "day-head",
                            h3 { "{m.label()}" }
                            span { "{cur.format(list.iter().map(|t| t.amount).sum::<i64>())}" }
                        }
                        ul { class: "tx-list",
                            for t in list.into_iter() {
                                TxRow { key: "{t.id}", tx: t, show_date: true }
                            }
                        }
                    }
                }
            }
        }
    }
}
