//! Currency converter: what an amount is worth in another currency, with the
//! rate's history. Rates come from Frankfurter (ECB, with history) when both
//! currencies have one there, else from open.er-api (today only). See
//! `finance_core::fx`.

use std::collections::HashMap;

use chrono::{DateTime, Duration, NaiveDate};
use dioxus::prelude::*;
use finance_core::fx::{
    CURRENCIES, DayRate, ERAPI_URL, FxCache, FxError, Source, currency, display_name, format_amount, format_grouped,
    format_rate, frankfurter_day_url, frankfurter_latest_url, frankfurter_series_url, parse_amount_input,
    parse_erapi, parse_frankfurter_day, parse_frankfurter_series, series_stats, source_for, with_markup,
};

use crate::bridge;
use crate::components::charts::{ChartCard, RateLine};
use crate::components::icons::{Icon, Svg};
use crate::fx_client::{fetch_text, flag_src, read_cache, write_cache};
use crate::store::use_store;

/// Quick picks under each side.
const LEFT_CHIPS: [&str; 3] = ["PHP", "USD", "EUR"];
const RIGHT_CHIPS: [&str; 3] = ["USD", "JPY", "SGD"];
const RANGES: [i64; 3] = [30, 60, 90];

#[derive(Clone, Copy, PartialEq)]
enum Side {
    From,
    To,
}

/// A pair's rate and where it came from.
#[derive(Clone, PartialEq)]
struct RateInfo {
    rate: f64,
    /// "Dec 18, 2026" or "Dec 20, 2026, 8:02 AM".
    as_of: String,
    /// The date the rate is for (Frankfurter), for the date picker.
    date: Option<NaiveDate>,
    source: Source,
    /// The fetch failed: this is the last rate saved on the device.
    offline: bool,
}

/// Fetches `url`; any failure (offline, HTTP error) reads as the plain
/// "Can't get rates right now." The detail goes to the console.
async fn fetch(url: &str) -> Result<String, String> {
    fetch_text(url).await.map_err(|e| {
        web_sys::console::warn_1(&format!("Currency: {url}: {e}").into());
        FxError::Network(e).to_string()
    })
}

fn now_unix() -> i64 {
    (js_sys::Date::now() / 1000.0) as i64
}

fn long_date(d: NaiveDate) -> String {
    d.format("%b %-d, %Y").to_string()
}

/// The rate for a pair, from the cache when it's fresh, else fetched.
async fn get_rate(
    from: String,
    to: String,
    date: Option<NaiveDate>,
    today: NaiveDate,
    mut cache: Signal<FxCache>,
) -> Result<RateInfo, String> {
    if from == to {
        return Ok(RateInfo { rate: 1.0, as_of: long_date(today), date: None, source: Source::Frankfurter, offline: false });
    }
    match source_for(&from, &to) {
        Source::Frankfurter => {
            let info = |r: DayRate, offline| RateInfo {
                rate: r.rate,
                as_of: long_date(r.date),
                date: Some(r.date),
                source: Source::Frankfurter,
                offline,
            };
            if let Some(day) = date {
                let body = fetch(&frankfurter_day_url(&from, &to, day)).await?;
                return parse_frankfurter_day(&body, &to).map(|r| info(r, false)).map_err(|e| e.to_string());
            }
            let key = format!("{from}-{to}");
            let saved = cache.peek().latest.get(&key).copied();
            if let Some((fetched_on, r)) = saved
                && fetched_on == today
            {
                return Ok(info(r, false));
            }
            let fetched = match fetch(&frankfurter_latest_url(&from, &to)).await {
                Ok(body) => parse_frankfurter_day(&body, &to).map_err(|e| e.to_string()),
                Err(e) => Err(e),
            };
            match (fetched, saved) {
                (Ok(r), _) => {
                    cache.with_mut(|c| {
                        c.latest.insert(key, (today, r));
                    });
                    write_cache(&cache.peek());
                    Ok(info(r, false))
                }
                (Err(_), Some((_, r))) => Ok(info(r, true)),
                (Err(e), None) => Err(e),
            }
        }
        Source::ErApi => {
            let saved = cache.peek().erapi.clone();
            let (rates, offline) = match saved {
                Some(r) if now_unix() < r.next_update => (r, false),
                saved => {
                    let fetched = match fetch(ERAPI_URL).await {
                        Ok(body) => parse_erapi(&body).map_err(|e| e.to_string()),
                        Err(e) => Err(e),
                    };
                    match (fetched, saved) {
                        (Ok(r), _) => {
                            cache.with_mut(|c| c.erapi = Some(r.clone()));
                            write_cache(&cache.peek());
                            (r, false)
                        }
                        (Err(_), Some(r)) => (r, true),
                        (Err(e), None) => return Err(e),
                    }
                }
            };
            let rate = rates.rate(&from, &to).ok_or_else(|| format!("No rate for {}.", display_name(&to)))?;
            let as_of = DateTime::from_timestamp(rates.updated, 0)
                .map(|t| long_date(t.date_naive()))
                .unwrap_or_default();
            Ok(RateInfo { rate, as_of, date: None, source: Source::ErApi, offline })
        }
    }
}

/// "₱64.14" or "AED 3.6731": a rate in a currency's own notation.
fn rate_in(code: &str, rate: f64) -> String {
    match currency(code).and_then(|c| c.symbol) {
        Some(symbol) => format!("{symbol}{}", format_rate(rate)),
        None => format!("{code} {}", format_rate(rate)),
    }
}

#[component]
pub fn Currency() -> Element {
    let store = use_store();
    let today = (store.today)();
    let mut cache = use_signal(read_cache);
    let mut from = use_signal(|| cache.peek().from.clone());
    let mut to = use_signal(|| cache.peek().to.clone());
    // What was typed, and in which box; the other box shows the conversion.
    let mut typed = use_signal(|| cache.peek().amount.clone());
    let mut side = use_signal(|| Side::From);
    let mut date = use_signal(|| None::<NaiveDate>);
    let mut markup = use_signal(|| cache.peek().markup.min(3));
    let mut range = use_signal(|| 30i64);
    let mut retry = use_signal(|| 0u32);
    let mut picker = use_signal(|| None::<Side>);
    let mut series_memo: Signal<HashMap<String, Vec<DayRate>>> = use_signal(HashMap::new);

    // Each result carries the request it answers. Dioxus keeps the previous
    // value while a new request runs, and the old pair's rate must not show
    // under the new pair's labels.
    let rate = use_resource(move || {
        let (f, t, d, _) = (from(), to(), date(), (retry(), (store.refreshes)()));
        async move {
            let key = (f.clone(), t.clone(), d);
            (key, get_rate(f, t, d, today, cache).await)
        }
    });
    let series = use_resource(move || {
        let (f, t, days, _) = (from(), to(), range(), (retry(), (store.refreshes)()));
        async move {
            let request = (f.clone(), t.clone(), days);
            if f == t || source_for(&f, &t) != Source::Frankfurter {
                return (request, None);
            }
            let key = format!("{f}-{t}-{days}");
            if let Some(points) = series_memo.peek().get(&key) {
                return (request, Some(Ok(points.clone())));
            }
            let url = frankfurter_series_url(&f, &t, today - Duration::days(days), today);
            let result = match fetch(&url).await {
                Ok(body) => parse_frankfurter_series(&body, &t).map_err(|e| e.to_string()),
                Err(e) => Err(e),
            };
            if let Ok(points) = &result {
                series_memo.with_mut(|m| {
                    m.insert(key, points.clone());
                });
            }
            (request, Some(result))
        }
    });

    // Remember the pair, amount and markup on this device.
    use_effect(move || {
        let (f, t, m) = (from(), to(), markup());
        let amount = if side() == Side::From { typed() } else { cache.peek().amount.clone() };
        cache.with_mut(|c| {
            c.from = f;
            c.to = t;
            c.amount = amount;
            c.markup = m;
        });
        write_cache(&cache.peek());
    });

    let info: Option<Result<RateInfo, String>> = rate
        .read()
        .clone()
        .filter(|(key, _)| *key == (from(), to(), date()))
        .map(|(_, result)| result);
    let history_points: Option<Option<Result<Vec<DayRate>, String>>> = series
        .read()
        .clone()
        .filter(|(key, _)| *key == (from(), to(), range()))
        .map(|(_, result)| result);
    let current = info.as_ref().and_then(|r| r.as_ref().ok()).cloned();
    let (f, t) = (from(), to());
    let amount = parse_amount_input(&typed());
    // Both amounts, once the rate is known.
    let amounts = current.as_ref().zip(amount).map(|(r, a)| match side() {
        Side::From => (a, a * r.rate),
        Side::To => (a / r.rate, a),
    });
    let left_text = match side() {
        Side::From => typed(),
        Side::To => amounts.map(|(a, _)| format_grouped(&f, a)).unwrap_or_default(),
    };
    let right_text = match side() {
        Side::To => typed(),
        Side::From => amounts.map(|(_, b)| format_grouped(&t, b)).unwrap_or_default(),
    };
    let source = source_for(&f, &t);
    let history = source == Source::Frankfurter && f != t;
    // The side without ECB rates, for "History isn't available for …".
    let no_history = display_name(if currency(&f).is_some_and(|c| c.frankfurter) { &t } else { &f });
    let extra_codes: Vec<String> = cache
        .read()
        .erapi
        .as_ref()
        .map(|r| r.rates.keys().filter(|k| currency(k).is_none()).cloned().collect())
        .unwrap_or_default();

    let mut choose = move |which: Side, code: String| {
        let (cur_from, cur_to) = (from.peek().clone(), to.peek().clone());
        match which {
            // Picking the other side's currency swaps the two.
            Side::From if code == cur_to => to.set(cur_from),
            Side::To if code == cur_from => from.set(cur_to),
            _ => {}
        }
        match which {
            Side::From => from.set(code),
            Side::To => to.set(code),
        }
        date.set(None);
        picker.set(None);
    };

    let shown_date = date().or(current.as_ref().and_then(|r| r.date)).unwrap_or(today);
    let mut step_date = move |days: i64| {
        let next = shown_date + Duration::days(days);
        if next <= today {
            date.set(Some(next));
        }
    };

    let markup_line = amounts.filter(|_| markup() > 0).map(|(_, b)| {
        let m = markup();
        let marked = format_amount(&t, with_markup(&f, b, m));
        if f == "PHP" {
            format!("With a {m}% bank markup you'd get {marked}")
        } else {
            format!("With a {m}% bank markup: {marked}")
        }
    });

    rsx! {
        div { class: "page currency-page",
            header { class: "page-head",
                h1 { class: "page-title", "Currency" }
            }
            p { class: "page-lede", "See what an amount is worth in another currency. Rates are for reference: banks and cards use their own." }

            div { class: "fx-grid",
                section { class: "panel fx-converter",
                    div { class: "fx-sides",
                        FxSide {
                            code: f.clone(),
                            text: left_text,
                            chips: LEFT_CHIPS.iter().map(|c| c.to_string()).collect::<Vec<_>>(),
                            label: "Amount to convert",
                            on_pick: move |_| picker.set(Some(Side::From)),
                            on_chip: move |code: String| choose(Side::From, code),
                            on_input: move |v: String| { typed.set(v); side.set(Side::From); },
                        }
                        button {
                            class: "icon-btn fx-swap",
                            "aria-label": "Swap currencies",
                            title: "Swap currencies",
                            onclick: move |_| {
                                let (a, b) = (from.peek().clone(), to.peek().clone());
                                from.set(b);
                                to.set(a);
                                // Keep the typed amount on the side it was typed in.
                                side.set(if side() == Side::From { Side::To } else { Side::From });
                                date.set(None);
                            },
                            Svg { icon: Icon::Exchange, size: 20 }
                        }
                        FxSide {
                            code: t.clone(),
                            text: right_text,
                            chips: RIGHT_CHIPS.iter().map(|c| c.to_string()).collect::<Vec<_>>(),
                            label: "Converted amount",
                            on_pick: move |_| picker.set(Some(Side::To)),
                            on_chip: move |code: String| choose(Side::To, code),
                            on_input: move |v: String| { typed.set(v); side.set(Side::To); },
                        }
                    }

                    div { class: "fx-options",
                        if history {
                            div { class: "fx-date",
                                span { class: "field-label", "Date" }
                                div { class: "fx-date-box",
                                    button { class: "icon-btn", "aria-label": "Day before", onclick: move |_| step_date(-1),
                                        Svg { icon: Icon::ChevronLeft, size: 18 } }
                                    input {
                                        r#type: "date",
                                        "aria-label": "Rate date",
                                        max: "{today}",
                                        value: "{shown_date}",
                                        onchange: move |e| if let Ok(d) = e.value().parse::<NaiveDate>() {
                                            date.set(if d >= today { None } else { Some(d) });
                                        },
                                    }
                                    button { class: "icon-btn", "aria-label": "Day after", disabled: shown_date >= today,
                                        onclick: move |_| step_date(1),
                                        Svg { icon: Icon::ChevronRight, size: 18 } }
                                }
                                if date().is_some() {
                                    button { class: "btn link", onclick: move |_| date.set(None), "Latest" }
                                }
                            }
                        }
                        label { class: "fx-markup",
                            span { class: "field-label", "Bank markup" }
                            select {
                                value: "{markup}",
                                onchange: move |e| if let Ok(v) = e.value().parse::<u8>() { markup.set(v.min(3)) },
                                for m in 0..=3u8 {
                                    option { value: "{m}", selected: m == markup(), if m == 0 { "None" } else { "{m}%" } }
                                }
                            }
                        }
                    }

                    match &info {
                        None => rsx! { p { class: "fx-result muted", "Getting rates…" } },
                        Some(Err(e)) => rsx! {
                            p { class: "form-error fx-result", role: "alert",
                                Svg { icon: Icon::Alert, size: 16 }
                                "{e} "
                                button { class: "btn link", onclick: move |_| retry += 1, "Retry" }
                            }
                        },
                        Some(Ok(r)) => rsx! {
                            p { class: "fx-result",
                                "1 {f} = {rate_in(&t, r.rate)}"
                                span { class: "fx-dot", "·" }
                                "1 {t} = {rate_in(&f, 1.0 / r.rate)}"
                            }
                            if let Some(line) = markup_line.clone() {
                                p { class: "fx-markup-line", "{line}" }
                            }
                            p { class: "fx-foot",
                                if r.offline { "Offline — rates from {r.as_of}" } else { "Rates from {r.as_of}" }
                                span { class: "fx-dot", "·" }
                                match r.source {
                                    Source::Frankfurter => rsx! { "ECB via Frankfurter" },
                                    Source::ErApi if bridge::in_tauri() => rsx! { "Rates by ExchangeRate-API (exchangerate-api.com)" },
                                    Source::ErApi => rsx! {
                                        a { href: "https://www.exchangerate-api.com", target: "_blank", rel: "noopener", "Rates by ExchangeRate-API" }
                                    },
                                }
                            }
                        },
                    }
                }

                if history {
                    ChartCard {
                        title: format!("{f} → {t}"),
                        subtitle: format!("Last {} days", range()),
                        class: "fx-chart".to_string(),
                        table: rsx! { SeriesTable { points: history_points.clone().flatten().and_then(|r| r.ok()).unwrap_or_default(), to: t.clone() } },
                        div { class: "fx-ranges", role: "group", "aria-label": "Period",
                            for days in RANGES {
                                button {
                                    key: "{days}",
                                    class: if range() == days { "chip on" } else { "chip" },
                                    "aria-pressed": "{range() == days}",
                                    onclick: move |_| range.set(days),
                                    "{days}D"
                                }
                            }
                        }
                        match history_points.clone() {
                            Some(Some(Ok(points))) => {
                                let stats = series_stats(&points);
                                rsx! {
                                    RateLine { points: points.clone(), label: format!("{f} to {t} over the last {} days", range()) }
                                    if let Some(s) = stats {
                                        dl { class: "account-facts fx-stats",
                                            div { dt { "Low" } dd { "{format_rate(s.low)}" } }
                                            div { dt { "Average" } dd { "{format_rate(s.avg)}" } }
                                            div { dt { "High" } dd { "{format_rate(s.high)}" } }
                                        }
                                    }
                                }
                            }
                            Some(Some(Err(_))) => rsx! { p { class: "muted chart-empty", "Can't load the rate history right now." } },
                            _ => rsx! { p { class: "muted chart-empty", "Loading…" } },
                        }
                    }
                } else if f != t {
                    section { class: "panel fx-chart",
                        p { class: "muted chart-empty", "History isn't available for {no_history}." }
                    }
                }
            }
        }

        if let Some(which) = picker() {
            CurrencyPicker {
                title: if which == Side::From { "Convert from".to_string() } else { "Convert to".to_string() },
                selected: if which == Side::From { f.clone() } else { t.clone() },
                extra: extra_codes,
                on_pick: move |code: String| choose(which, code),
                on_close: move |_| picker.set(None),
            }
        }
    }
}

#[component]
fn Flag(code: String) -> Element {
    match flag_src(&code) {
        Some(src) => rsx! { img { class: "fx-flag", src, alt: "" } },
        None => rsx! { span { class: "fx-flag fx-flag-none", "aria-hidden": "true", "{code.chars().take(2).collect::<String>()}" } },
    }
}

#[component]
fn FxSide(
    code: String,
    text: String,
    chips: Vec<String>,
    label: &'static str,
    on_pick: EventHandler<()>,
    on_chip: EventHandler<String>,
    on_input: EventHandler<String>,
) -> Element {
    let name = display_name(&code);
    rsx! {
        div { class: "fx-side",
            button {
                class: "fx-pick",
                "aria-haspopup": "dialog",
                "aria-label": "Currency: {name}. Change",
                onclick: move |_| on_pick.call(()),
                Flag { code: code.clone() }
                span { class: "fx-code", "{code}" }
                span { class: "fx-name", "{name}" }
                Svg { icon: Icon::ArrowDown, size: 16 }
            }
            input {
                class: "fx-amount",
                r#type: "text",
                inputmode: "decimal",
                "aria-label": "{label} in {name}",
                placeholder: "0",
                value: "{text}",
                oninput: move |e| on_input.call(e.value()),
            }
            div { class: "fx-chips",
                for chip in chips {
                    button {
                        key: "{chip}",
                        class: if chip == code { "chip on" } else { "chip" },
                        "aria-pressed": "{chip == code}",
                        onclick: {
                            let chip = chip.clone();
                            move |_| on_chip.call(chip.clone())
                        },
                        "{chip}"
                    }
                }
            }
        }
    }
}

#[component]
fn CurrencyPicker(
    title: String,
    selected: String,
    extra: Vec<String>,
    on_pick: EventHandler<String>,
    on_close: EventHandler<()>,
) -> Element {
    let mut query = use_signal(String::new);
    let q = query().trim().to_lowercase();
    let codes: Vec<String> = CURRENCIES
        .iter()
        .map(|c| c.code.to_string())
        .chain(extra)
        .filter(|code| q.is_empty() || code.to_lowercase().contains(&q) || display_name(code).to_lowercase().contains(&q))
        .collect();
    rsx! {
        crate::components::widgets::Modal { title, on_close: move |_| on_close.call(()),
            div { class: "fx-picker",
                input {
                    class: "fx-search",
                    r#type: "search",
                    placeholder: "Search currencies",
                    "aria-label": "Search currencies",
                    value: "{query}",
                    onmounted: move |e| async move { let _ = e.set_focus(true).await; },
                    oninput: move |e| query.set(e.value()),
                }
                if codes.is_empty() {
                    p { class: "muted", "No currency matches “{query}”." }
                }
                ul { class: "fx-list",
                    for code in codes {
                        li { key: "{code}",
                            button {
                                class: if code == selected { "fx-option on" } else { "fx-option" },
                                onclick: {
                                    let code = code.clone();
                                    move |_| on_pick.call(code.clone())
                                },
                                Flag { code: code.clone() }
                                span { class: "fx-code", "{code}" }
                                span { class: "fx-name", "{display_name(&code)}" }
                                if code == selected {
                                    Svg { icon: Icon::Check, size: 16 }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn SeriesTable(points: Vec<DayRate>, to: String) -> Element {
    rsx! {
        table { class: "data-table",
            thead { tr { th { "Date" } th { class: "num", "Rate ({to})" } } }
            tbody {
                for p in points.iter().rev() {
                    tr { key: "{p.date}",
                        td { "{long_date(p.date)}" }
                        td { class: "num", "{format_rate(p.rate)}" }
                    }
                }
            }
        }
    }
}
