//! Stocks: every Philippine Stock Exchange stock with its latest price, the
//! day's change and volume. Prices come from Phisix and are kept on this
//! device only (`localStorage` key `runway-stocks`). See `finance_core::stocks`.

use std::cmp::Ordering;
use std::collections::BTreeSet;

use chrono::NaiveDate;
use dioxus::prelude::*;
use finance_core::Quote;
use finance_core::fx::{DayRate, series_stats};
use finance_core::stocks::{
    HISTORY_RANGES, HistoryCache, is_weekly, MarketFilter, MarketSort, PHISIX_URLS, StockCache, breadth, direction, format_change,
    format_price, format_volume, history_url, load_history_cache, load_stock_cache, market_view, parse_day_close,
    parse_phisix, period_change,
};

use crate::components::charts::RateLine;
use crate::components::icons::{Icon, Svg};
use crate::components::widgets::Modal;
use crate::fx_client::fetch_text;
use crate::store::use_store;

const CACHE_KEY: &str = "runway-stocks";
/// Past closing prices per stock, kept on the device.
const HISTORY_KEY: &str = "runway-stock-history";
/// History requests running at once, to go easy on the free feed.
const WORKERS: usize = 6;
const SAVE_EVERY: usize = 20;

const SORTS: [(MarketSort, &str); 5] = [
    (MarketSort::MostActive, "Most active"),
    (MarketSort::Gainers, "Biggest gainers"),
    (MarketSort::Losers, "Biggest losers"),
    (MarketSort::Price, "Highest price"),
    (MarketSort::Symbol, "Symbol A–Z"),
];

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

fn read_cache() -> StockCache {
    let saved = storage().and_then(|s| s.get_item(CACHE_KEY).ok().flatten());
    load_stock_cache(saved.as_deref())
}

fn write_cache(cache: &StockCache) {
    if let (Some(s), Ok(json)) = (storage(), serde_json::to_string(cache)) {
        let _ = s.set_item(CACHE_KEY, &json);
    }
}

fn read_history() -> HistoryCache {
    let saved = storage().and_then(|s| s.get_item(HISTORY_KEY).ok().flatten());
    load_history_cache(saved.as_deref())
}

fn write_history(cache: &HistoryCache) {
    if let (Some(s), Ok(json)) = (storage(), serde_json::to_string(cache)) {
        let _ = s.set_item(HISTORY_KEY, &json);
    }
}

fn now_unix() -> i64 {
    (js_sys::Date::now() / 1000.0) as i64
}

/// The latest prices, from the first feed that answers.
async fn fetch_prices() -> Result<StockCache, String> {
    let mut last = String::new();
    for url in PHISIX_URLS {
        match fetch_text(url).await {
            Ok(body) => match parse_phisix(&body, now_unix()) {
                Ok(cache) => return Ok(cache),
                Err(e) => last = format!("{url}: {e:?}"),
            },
            Err(e) => last = format!("{url}: {e}"),
        }
    }
    web_sys::console::warn_1(&format!("Stocks: {last}").into());
    Err("Can't get stock prices right now.".into())
}

fn trend_class(pct: f64) -> &'static str {
    match direction(pct) {
        Ordering::Greater => "up",
        Ordering::Less => "down",
        Ordering::Equal => "flat",
    }
}

#[component]
pub fn Stocks() -> Element {
    let mut prices = use_signal(read_cache);
    let mut loading = use_signal(|| false);
    let mut failed = use_signal(|| false);
    let mut query = use_signal(String::new);
    let mut filter = use_signal(MarketFilter::default);
    let mut sort = use_signal(MarketSort::default);
    let mut selected = use_signal(|| None::<Quote>);

    let mut refresh = move |force: bool| {
        if *loading.peek() || (!force && !prices.peek().is_stale(now_unix())) {
            return;
        }
        loading.set(true);
        spawn(async move {
            match fetch_prices().await {
                Ok(cache) => {
                    write_cache(&cache);
                    prices.set(cache);
                    failed.set(false);
                }
                Err(_) => failed.set(true),
            }
            loading.set(false);
        });
    };
    // On opening the page, and when it's pulled down.
    let store = use_store();
    let opened_at = use_hook(|| *store.refreshes.peek());
    use_effect(move || refresh((store.refreshes)() != opened_at));

    let cache = prices.read();
    let total = cache.quotes.len();
    let counts = breadth(&cache.quotes);
    let rows = market_view(&cache.quotes, &query(), filter(), sort());
    let as_of_date = cache.as_of;
    let as_of = as_of_date.map(|d| d.format("%b %-d, %Y").to_string());
    drop(cache);
    let shown = rows.len();
    let filters = [
        (MarketFilter::All, "All", total),
        (MarketFilter::Gainers, "Gainers", counts.gainers),
        (MarketFilter::Losers, "Losers", counts.losers),
        (MarketFilter::Unchanged, "Unchanged", counts.unchanged),
    ];

    rsx! {
        div { class: "page stocks-page",
            header { class: "page-head",
                h1 { class: "page-title", "Stocks" }
            }
            p { class: "page-lede",
                "Every stock on the Philippine Stock Exchange with its latest price and the day's move. For reference only: prices come from a free community feed and may be delayed."
            }

            section { class: "panel",
                div { class: "stock-tools",
                    input {
                        class: "stock-search",
                        r#type: "search",
                        placeholder: "Search symbol or company",
                        "aria-label": "Search stocks",
                        value: "{query}",
                        oninput: move |e| query.set(e.value()),
                    }
                    label { class: "stock-sort",
                        span { class: "field-label", "Sort" }
                        select {
                            onchange: move |e| if let Some((s, _)) = SORTS.iter().find(|(_, l)| *l == e.value()) { sort.set(*s) },
                            for (s, label) in SORTS {
                                option { value: "{label}", selected: s == sort(), "{label}" }
                            }
                        }
                    }
                }
                div { class: "chips stock-filters", role: "group", "aria-label": "Show",
                    for (f, label, n) in filters {
                        button {
                            key: "{label}",
                            class: if filter() == f { "chip on" } else { "chip" },
                            "aria-pressed": "{filter() == f}",
                            onclick: move |_| filter.set(f),
                            "{label}"
                            span { class: "chip-note", "{n}" }
                        }
                    }
                }

                if total == 0 {
                    p { class: "muted chart-empty",
                        if loading() { "Getting prices…" } else { "No prices yet." }
                    }
                } else if rows.is_empty() {
                    p { class: "muted chart-empty", "No stock matches “{query}”." }
                } else {
                    div { class: "stock-table-wrap",
                        table { class: "data-table stock-table",
                            thead {
                                tr {
                                    th { scope: "col", "Stock" }
                                    th { scope: "col", class: "num", "Price" }
                                    th { scope: "col", class: "num", "Change" }
                                    th { scope: "col", class: "num stock-volume", "Volume" }
                                }
                            }
                            tbody {
                                for q in rows {
                                    tr { key: "{q.symbol}", class: "stock-tr",
                                        onclick: {
                                            let q = q.clone();
                                            move |_| selected.set(Some(q.clone()))
                                        },
                                        td {
                                            button {
                                                class: "stock-open",
                                                "aria-haspopup": "dialog",
                                                "aria-label": "{q.symbol}, {q.name}: details",
                                                span { class: "stock-symbol", "{q.symbol}" }
                                                span { class: "stock-name", "{q.name}" }
                                            }
                                        }
                                        td { class: "num", "{format_price(q.price)}" }
                                        td { class: "num {trend_class(q.change_pct)}", "{format_change(q.change_pct)}" }
                                        td { class: "num stock-volume", "{format_volume(q.volume)}" }
                                    }
                                }
                            }
                        }
                    }
                    if shown < total {
                        p { class: "field-hint stock-count", "Showing {shown} of {total} stocks." }
                    }
                }
            }

            p { class: "stock-foot",
                if loading() && total > 0 {
                    "Getting prices…"
                } else if failed() && total == 0 {
                    span { class: "form-error", role: "alert", Svg { icon: Icon::Alert, size: 16 } "Can't get stock prices right now." }
                } else if let Some(d) = as_of {
                    if failed() { "Offline — prices from {d}" } else { "Prices from {d}" }
                }
                span { class: "fx-dot", "·" }
                "PSE data via Phisix"
                button { class: "btn link mouse-only", disabled: loading(), onclick: move |_| refresh(true), "Refresh" }
            }
        }

        if let Some(q) = selected() {
            StockDetails { quote: q, as_of: as_of_date, on_close: move |_| selected.set(None) }
        }
    }
}

/// One stock: its latest price and a chart of its closing prices.
#[component]
fn StockDetails(quote: Quote, as_of: Option<NaiveDate>, on_close: EventHandler<()>) -> Element {
    let store = use_store();
    let today = (store.today)();
    let mut history = use_signal(read_history);
    let mut range = use_signal(|| HISTORY_RANGES[0].0);
    // Days asked for while this is open, the ones still to ask, the requests
    // running, and how many failed for lack of a connection.
    let mut requested = use_signal(BTreeSet::<NaiveDate>::new);
    let mut queue = use_signal(Vec::<NaiveDate>::new);
    let mut active = use_signal(|| 0usize);
    let mut failures = use_signal(|| 0usize);
    let mut retry = use_signal(|| 0u32);
    // Days fetched since the last save; saved every `SAVE_EVERY`, so closing
    // the dialog halfway through a year keeps what came in.
    let mut unsaved = use_signal(|| 0usize);
    let symbol = quote.symbol.clone();

    use_effect({
        let symbol = symbol.clone();
        move || {
            let (days, _) = (range(), retry());
            let mut todo = history.peek().missing_days(&symbol, today, days);
            todo.retain(|d| !requested.peek().contains(d));
            if todo.is_empty() {
                return;
            }
            requested.write().extend(todo.iter().copied());
            queue.write().extend(todo);
            let start = WORKERS.saturating_sub(*active.peek()).min(queue.peek().len());
            for _ in 0..start {
                active += 1;
                let symbol = symbol.clone();
                spawn(async move {
                    loop {
                        let next = queue.write().pop();
                        let Some(day) = next else { break };
                        match fetch_text(&history_url(&symbol, day)).await {
                            Ok(body) => {
                                let close = parse_day_close(&body, &symbol, day).map(|p| p.rate);
                                history.write().record(&symbol, day, close);
                            }
                            // The feed answers an error for days without trading.
                            Err(e) if e.starts_with("HTTP") => history.write().record(&symbol, day, None),
                            Err(_) => {
                                failures += 1;
                                continue;
                            }
                        }
                        unsaved += 1;
                        if *unsaved.peek() >= SAVE_EVERY {
                            unsaved.set(0);
                            write_history(&history.peek());
                        }
                    }
                    active -= 1;
                    if *active.peek() == 0 {
                        unsaved.set(0);
                        history.with_mut(|h| h.prune(today));
                        write_history(&history.peek());
                    }
                });
            }
        }
    });

    let days = range();
    let latest = as_of.map(|d| DayRate { date: d.min(today), rate: quote.price });
    let points = history.read().points(&quote.symbol, today, days, latest);
    let pending = queue.read().len() + active();
    let asked = history.peek().missing_days(&quote.symbol, today, days).len();
    let stats = series_stats(&points);
    let change = period_change(&points);
    let (label, period) =
        HISTORY_RANGES.iter().find(|(d, _, _)| *d == days).map(|(_, l, p)| (*l, *p)).unwrap_or(("1M", "1 month"));

    rsx! {
        Modal { title: quote.symbol.clone(), wide: true, on_close: move |_| on_close.call(()),
            div { class: "stock-details",
                p { class: "stock-company", "{quote.name}" }
                div { class: "stock-quote",
                    span { class: "stock-price", "{format_price(quote.price)}" }
                    span { class: "stock-change {trend_class(quote.change_pct)}", "{format_change(quote.change_pct)} today" }
                }
                dl { class: "account-facts stock-facts",
                    div { dt { "Volume" } dd { "{format_volume(quote.volume)} shares" } }
                    if let Some(c) = change {
                        div { dt { "Over {period}" } dd { class: "{trend_class(c)}", "{format_change(c)}" } }
                    }
                    if let Some(s) = stats {
                        div { dt { "Low" } dd { "{format_price(s.low)}" } }
                        div { dt { "High" } dd { "{format_price(s.high)}" } }
                    }
                }
                div { class: "fx-ranges", role: "group", "aria-label": "Period",
                    for (d, l, _) in HISTORY_RANGES {
                        button {
                            key: "{l}",
                            class: if days == d { "chip on" } else { "chip" },
                            "aria-pressed": "{days == d}",
                            // Focus starts here, so Escape closes the dialog.
                            onmounted: move |e| async move {
                                if d == HISTORY_RANGES[0].0 {
                                    let _ = e.set_focus(true).await;
                                }
                            },
                            onclick: move |_| range.set(d),
                            "{l}"
                        }
                    }
                }
                if points.len() >= 2 {
                    RateLine { points: points.clone(), label: format!("{} closing prices, last {label}", quote.symbol) }
                }
                if pending > 0 {
                    p { class: "muted stock-loading", "Loading prices… {asked} days to go" }
                } else if failures() > 0 && points.len() < 2 {
                    p { class: "form-error", role: "alert",
                        Svg { icon: Icon::Alert, size: 16 }
                        "Can't load the price history right now. "
                        button { class: "btn link", onclick: move |_| { failures.set(0); requested.write().clear(); retry += 1; }, "Retry" }
                    }
                } else if points.len() < 2 {
                    p { class: "muted chart-empty", "No price history for this period." }
                }
                if let Some(s) = stats.filter(|_| points.len() >= 2) {
                    p { class: "field-hint",
                        if is_weekly(days) {
                            "Average {format_price(s.avg)} · weekly closing prices, {points.len()} weeks"
                        } else {
                            "Average {format_price(s.avg)} · closing prices over {points.len()} trading days"
                        }
                    }
                }
            }
        }
    }
}
