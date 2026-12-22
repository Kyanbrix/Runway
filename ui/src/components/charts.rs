//! Hand-drawn SVG charts. Each chart measures its container and draws in real
//! pixels, so text stays the same size at every window width.

use dioxus::prelude::*;
use finance_core::fx::{DayRate, axis_date, format_rate, series_stats};
use finance_core::{Currency, PESO};

use super::icons::{Icon, Svg};

const HEIGHT: f64 = 220.0;

/// Rounds an axis maximum up to a clean value and returns (max, step).
fn nice_scale(max: f64, ticks: u32) -> (f64, f64) {
    if max <= 0.0 {
        return (ticks as f64, 1.0);
    }
    let raw = max / ticks as f64;
    let mag = 10f64.powf(raw.log10().floor());
    let norm = raw / mag;
    let step = if norm <= 1.0 {
        1.0
    } else if norm <= 2.0 {
        2.0
    } else if norm <= 2.5 {
        2.5
    } else if norm <= 5.0 {
        5.0
    } else {
        10.0
    } * mag;
    ((max / step).ceil() * step, step)
}

/// Axis tick text in one style per axis: compact ("₱12K") once the axis reaches
/// 10,000 units, whole numbers below that.
fn axis_label(cur: &Currency, cents: f64, axis_max: f64) -> String {
    let units = cents / 100.0;
    if axis_max / 100.0 < 10_000.0 {
        return cur.format_whole(cents.round() as i64);
    }
    if units == 0.0 {
        return format!("{}0", cur.symbol);
    }
    let (v, suffix) = if units >= 1_000_000.0 {
        (units / 1_000_000.0, "M")
    } else {
        (units / 1_000.0, "K")
    };
    let text = format!("{v:.1}");
    format!(
        "{}{}{suffix}",
        cur.symbol,
        text.strip_suffix(".0").unwrap_or(&text)
    )
}

/// A column with a 4px rounded top and a square base.
fn column_path(x: f64, y: f64, w: f64, h: f64) -> String {
    if h <= 0.5 {
        return String::new();
    }
    let r = 4.0f64.min(w / 2.0).min(h);
    format!(
        "M{x},{b} V{yr} Q{x},{y} {xr},{y} H{xw_r} Q{xw},{y} {xw},{yr} V{b} Z",
        b = y + h,
        yr = y + r,
        xr = x + r,
        xw_r = x + w - r,
        xw = x + w,
    )
}

/// Tooltip anchored at (x, y) in the chart's pixel space, kept inside the frame.
#[component]
fn Tooltip(x: f64, y: f64, width: f64, lines: Vec<String>) -> Element {
    let align = if x < 90.0 {
        "translate(-8px, calc(-100% - 10px))"
    } else if x > width - 90.0 {
        "translate(calc(-100% + 8px), calc(-100% - 10px))"
    } else {
        "translate(-50%, calc(-100% - 10px))"
    };
    rsx! {
        div {
            class: "chart-tooltip",
            role: "status",
            style: "left: {x}px; top: {y}px; transform: {align};",
            {lines.iter().enumerate().map(|(i, l)| rsx! {
                div { key: "{i}", class: if i == 0 { "tt-title" } else { "tt-line" }, "{l}" }
            })}
        }
    }
}

/// Frame with a title, an optional subtitle and a chart/table toggle.
#[component]
pub fn ChartCard(
    title: String,
    #[props(default)] subtitle: String,
    #[props(default)] class: String,
    #[props(default)] legend: Option<Element>,
    table: Element,
    children: Element,
) -> Element {
    let mut show_table = use_signal(|| false);
    let label = if show_table() {
        "Show chart"
    } else {
        "Show table"
    };
    let icon = if show_table() {
        Icon::Chart
    } else {
        Icon::Table
    };
    rsx! {
        section { class: "panel chart-card {class}",
            header { class: "panel-head",
                div {
                    h2 { class: "panel-title", "{title}" }
                    if !subtitle.is_empty() {
                        p { class: "panel-sub", "{subtitle}" }
                    }
                }
                button {
                    class: "icon-btn",
                    title: "{label}",
                    "aria-label": "{label}",
                    "aria-pressed": "{show_table}",
                    onclick: move |_| show_table.toggle(),
                    Svg { icon, size: 18 }
                }
            }
            if let Some(legend) = legend {
                {legend}
            }
            if show_table() {
                div { class: "chart-table-wrap", {table} }
            } else {
                {children}
            }
        }
    }
}

/// A chart's width. It starts narrow enough for any phone: until the first
/// measurement a wider one makes the whole page wider than the screen.
fn use_width() -> Signal<f64> {
    use_signal(|| 280.0)
}

// ---------------------------------------------------------------------------
// Daily spending columns with the daily allowance as a reference line.
// ---------------------------------------------------------------------------

/// Space between the centres of two day labels so they don't touch ("20" next
/// to "21" in the bold today style is about 24px wide).
const MIN_LABEL_GAP: f64 = 26.0;

#[component]
pub fn DailyBars(
    values: Vec<i64>,
    /// Number of days to draw (days after today are left empty).
    shown: usize,
    allowance: i64,
    /// Labels per day for tooltips, e.g. "Sat, Dec 12".
    day_labels: Vec<String>,
    today: Option<usize>,
) -> Element {
    let cur = PESO;
    let mut width = use_width();
    let mut hover = use_signal(|| None::<usize>);
    let w = width().max(260.0);
    let (ml, mr, mt, mb) = (52.0, 12.0, 18.0, 26.0);
    let pw = w - ml - mr;
    let ph = HEIGHT - mt - mb;
    let n = values.len().max(1);
    let data_max = values
        .iter()
        .take(shown)
        .copied()
        .max()
        .unwrap_or(0)
        .max(allowance) as f64;
    let (ymax, step) = nice_scale(data_max * 1.08, 4);
    let y = |v: f64| mt + ph - (v / ymax) * ph;
    let band = pw / n as f64;
    let bar_w = (band - 2.0).clamp(2.0, 18.0);

    let ticks: Vec<f64> = (0..)
        .map(|i| i as f64 * step)
        .take_while(|v| *v <= ymax + 0.5)
        .collect();
    let label_every = if band >= 22.0 {
        1
    } else if band >= 11.0 {
        3
    } else {
        5
    };
    let allowance_y = y(allowance as f64);
    let allowance_label = format!("Daily plan {}", cur.format_whole(allowance));

    let tooltip = hover().filter(|i| *i < shown).map(|i| {
        let v = values[i];
        let cx = ml + band * i as f64 + band / 2.0;
        let mut lines = vec![
            day_labels.get(i).cloned().unwrap_or_default(),
            format!("Spent {}", cur.format(v)),
        ];
        if allowance > 0 && v > allowance {
            lines.push(format!(
                "{} over the daily plan",
                cur.format_whole(v - allowance)
            ));
        }
        (cx, y(v as f64), lines)
    });

    rsx! {
        div {
            class: "chart-frame",
            onresize: move |e| if let Ok(s) = e.get_content_box_size() { width.set(s.width) },
            onmouseleave: move |_| hover.set(None),
            svg {
                width: "{w}",
                height: "{HEIGHT}",
                role: "img",
                "aria-label": "Day-to-day spending this month compared with the daily plan",
                // Gridlines and y ticks
                {ticks.iter().map(|t| {
                    let ty = y(*t);
                    let label = axis_label(&cur, *t, ymax);
                    rsx! {
                        g { key: "{t}",
                            line { class: if *t == 0.0 { "axis" } else { "grid" }, x1: "{ml}", x2: "{w - mr}", y1: "{ty}", y2: "{ty}" }
                            text { class: "tick", x: "{ml - 8.0}", y: "{ty}", text_anchor: "end", dominant_baseline: "middle", "{label}" }
                        }
                    }
                })}
                // Columns
                {values.iter().take(shown).enumerate().map(|(i, v)| {
                    let x = ml + band * i as f64 + (band - bar_w) / 2.0;
                    let top = y(*v as f64);
                    let h = mt + ph - top;
                    let over = allowance > 0 && *v > allowance;
                    let active = hover() == Some(i);
                    let class = match (over, active) {
                        (true, true) => "col over active",
                        (true, false) => "col over",
                        (false, true) => "col active",
                        (false, false) => "col",
                    };
                    rsx! { path { key: "{i}", class: "{class}", d: column_path(x, top, bar_w, h) } }
                })}
                // Reference line: daily allowance
                if allowance > 0 {
                    line { class: "ref-line", x1: "{ml}", x2: "{w - mr}", y1: "{allowance_y}", y2: "{allowance_y}" }
                    text { class: "ref-label", x: "{w - mr}", y: "{allowance_y - 6.0}", text_anchor: "end", "{allowance_label}" }
                }
                // X ticks
                {(0..n).filter(|i| {
                    // Today's label wins: drop a regular label close enough to overlap it.
                    let clear_of_today = today.is_none_or(|t| (t.abs_diff(*i) as f64) * band >= MIN_LABEL_GAP);
                    Some(*i) == today || (i % label_every == 0 && clear_of_today)
                }).map(|i| {
                    let x = ml + band * i as f64 + band / 2.0;
                    let is_today = Some(i) == today;
                    rsx! {
                        text {
                            key: "{i}",
                            class: if is_today { "tick today" } else { "tick" },
                            x: "{x}", y: "{HEIGHT - 8.0}", text_anchor: "middle",
                            "{i + 1}"
                        }
                    }
                })}
                // Hit targets, wider than the marks
                {(0..shown).map(|i| {
                    let x = ml + band * i as f64;
                    rsx! {
                        rect {
                            key: "{i}",
                            class: "hit",
                            x: "{x}", y: "{mt}", width: "{band}", height: "{ph}",
                            onmouseenter: move |_| hover.set(Some(i)),
                        }
                    }
                })}
            }
            if let Some((x, ty, lines)) = tooltip {
                Tooltip { x, y: ty, width: w, lines }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Cumulative spending against an even pace through the month.
// ---------------------------------------------------------------------------

#[component]
pub fn PaceLine(
    cumulative: Vec<i64>,
    pace: Vec<i64>,
    days: u32,
    plan: i64,
    projected: i64,
) -> Element {
    let cur = PESO;
    let mut width = use_width();
    let mut hover = use_signal(|| None::<usize>);
    let w = width().max(260.0);
    let (ml, mr, mt, mb) = (52.0, 16.0, 18.0, 26.0);
    let pw = w - ml - mr;
    let ph = HEIGHT - mt - mb;
    let days_f = days.max(1) as f64;
    let last = cumulative.last().copied().unwrap_or(0);
    let show_projection = !cumulative.is_empty() && (cumulative.len() as u32) < days;
    let top_value = plan
        .max(last)
        .max(if show_projection { projected } else { 0 }) as f64;
    let (ymax, step) = nice_scale(top_value * 1.05, 4);
    // Day d (1-based) sits at the end of its slot: day 0 is the month start.
    let x = |day: f64| ml + (day / days_f) * pw;
    let y = |v: f64| mt + ph - (v / ymax) * ph;

    let ticks: Vec<f64> = (0..)
        .map(|i| i as f64 * step)
        .take_while(|v| *v <= ymax + 0.5)
        .collect();
    let mut line = format!("M{},{}", x(0.0), y(0.0));
    for (i, v) in cumulative.iter().enumerate() {
        line.push_str(&format!(" L{},{}", x(i as f64 + 1.0), y(*v as f64)));
    }
    let n = cumulative.len() as f64;
    let area = if cumulative.is_empty() {
        String::new()
    } else {
        format!("{line} L{},{} L{},{} Z", x(n), y(0.0), x(0.0), y(0.0))
    };
    let end = (x(n), y(last as f64));
    let x_labels: Vec<u32> = [1u32, 8, 15, 22, days]
        .into_iter()
        .filter(|d| *d <= days)
        .collect();
    let plan_label = format!("Plan {}", cur.format_compact(plan));
    let mut pace_path = format!("M{},{}", x(0.0), y(0.0));
    for (i, v) in pace.iter().enumerate() {
        pace_path.push_str(&format!(" L{},{}", x(i as f64 + 1.0), y(*v as f64)));
    }
    let proj_label = format!("Projected {}", cur.format_compact(projected));
    let proj_end = (x(days_f), y(projected as f64));
    // Keep the projection label from sitting on the plan label.
    let proj_label_y = if (proj_end.1 - y(plan as f64)).abs() < 16.0 {
        proj_end.1 + 16.0
    } else {
        proj_end.1 - 8.0
    };

    let tooltip = hover().filter(|i| *i < cumulative.len()).map(|i| {
        let spent = cumulative[i];
        let even = pace.get(i).copied().unwrap_or(0);
        let diff = spent - even;
        let verdict = if diff > 0 {
            format!("{} ahead of even pace", cur.format_whole(diff))
        } else {
            format!("{} under even pace", cur.format_whole(-diff))
        };
        (
            x(i as f64 + 1.0),
            y(spent as f64),
            vec![
                format!("Day {}", i + 1),
                format!("Spent so far {}", cur.format_whole(spent)),
                verdict,
            ],
        )
    });
    let hover_x = hover()
        .filter(|i| *i < cumulative.len())
        .map(|i| x(i as f64 + 1.0));

    rsx! {
        div {
            class: "chart-frame",
            onresize: move |e| if let Ok(s) = e.get_content_box_size() { width.set(s.width) },
            onmouseleave: move |_| hover.set(None),
            svg {
                width: "{w}",
                height: "{HEIGHT}",
                role: "img",
                "aria-label": "Running total of spending compared with an even pace to the monthly plan",
                {ticks.iter().map(|t| {
                    let ty = y(*t);
                    let label = axis_label(&cur, *t, ymax);
                    rsx! {
                        g { key: "{t}",
                            line { class: if *t == 0.0 { "axis" } else { "grid" }, x1: "{ml}", x2: "{w - mr}", y1: "{ty}", y2: "{ty}" }
                            text { class: "tick", x: "{ml - 8.0}", y: "{ty}", text_anchor: "end", dominant_baseline: "middle", "{label}" }
                        }
                    }
                })}
                {x_labels.iter().map(|d| {
                    let tx = x(*d as f64 - 0.5);
                    rsx! { text { key: "{d}", class: "tick", x: "{tx}", y: "{HEIGHT - 8.0}", text_anchor: "middle", "{d}" } }
                })}
                if plan > 0 {
                    path { class: "ref-line", d: "{pace_path}" }
                    text { class: "ref-label", x: "{x(days_f)}", y: "{y(plan as f64) - 8.0}", text_anchor: "end", "{plan_label}" }
                }
                if !area.is_empty() {
                    path { class: "area", d: "{area}" }
                }
                if show_projection {
                    line { class: "projection", x1: "{end.0}", y1: "{end.1}", x2: "{proj_end.0}", y2: "{proj_end.1}" }
                    text { class: "ref-label", x: "{proj_end.0}", y: "{proj_label_y}", text_anchor: "end", "{proj_label}" }
                }
                if let Some(hx) = hover_x {
                    line { class: "crosshair", x1: "{hx}", x2: "{hx}", y1: "{mt}", y2: "{mt + ph}" }
                }
                path { class: "line", d: "{line}" }
                if !cumulative.is_empty() {
                    circle { class: "dot", cx: "{end.0}", cy: "{end.1}", r: "4.5" }
                }
                {(0..cumulative.len()).map(|i| {
                    let x0 = x(i as f64 + 0.5);
                    let bw = pw / days_f;
                    rsx! {
                        rect { key: "{i}", class: "hit", x: "{x0}", y: "{mt}", width: "{bw}", height: "{ph}",
                            onmouseenter: move |_| hover.set(Some(i)) }
                    }
                })}
            }
            if let Some((tx, ty, lines)) = tooltip {
                Tooltip { x: tx, y: ty, width: w, lines }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// An exchange rate over time (the Currency page).
// ---------------------------------------------------------------------------

#[component]
pub fn RateLine(points: Vec<DayRate>, label: String) -> Element {
    let mut width = use_width();
    let mut hover = use_signal(|| None::<usize>);
    let w = width().max(260.0);
    let (ml, mr, mt, mb) = (58.0, 16.0, 18.0, 26.0);
    let pw = w - ml - mr;
    let ph = HEIGHT - mt - mb;
    let n = points.len();
    let Some(stats) = series_stats(&points) else {
        return rsx! { p { class: "muted chart-empty", "No rates for this period." } };
    };
    // The rate moves within a narrow band: scale to it, not from zero.
    let pad = ((stats.high - stats.low) * 0.08).max(stats.high.abs() * 0.002);
    let (ymin, ymax) = (stats.low - pad, stats.high + pad);
    let x = |i: usize| if n == 1 { ml + pw / 2.0 } else { ml + i as f64 / (n - 1) as f64 * pw };
    let y = |v: f64| mt + ph - (v - ymin) / (ymax - ymin) * ph;
    let mut line = String::new();
    for (i, p) in points.iter().enumerate() {
        line.push_str(&format!("{}{},{} ", if i == 0 { "M" } else { "L" }, x(i), y(p.rate)));
    }
    let area = format!("{line}L{},{} L{},{} Z", x(n - 1), mt + ph, x(0), mt + ph);
    let ticks = [stats.low, (stats.low + stats.high) / 2.0, stats.high];
    let mut x_labels = vec![0, n / 2, n - 1];
    x_labels.dedup();
    let tooltip = hover().filter(|i| *i < n).map(|i| {
        let p = points[i];
        (x(i), y(p.rate), vec![p.date.format("%b %-d, %Y").to_string(), format_rate(p.rate)])
    });
    let slot = pw / n as f64;
    rsx! {
        div {
            class: "chart-frame",
            onresize: move |e| if let Ok(s) = e.get_content_box_size() { width.set(s.width) },
            onmouseleave: move |_| hover.set(None),
            svg {
                width: "{w}",
                height: "{HEIGHT}",
                role: "img",
                "aria-label": "{label}",
                {ticks.iter().enumerate().map(|(i, t)| {
                    let ty = y(*t);
                    rsx! {
                        g { key: "{i}",
                            line { class: "grid", x1: "{ml}", x2: "{w - mr}", y1: "{ty}", y2: "{ty}" }
                            text { class: "tick", x: "{ml - 8.0}", y: "{ty}", text_anchor: "end", dominant_baseline: "middle", "{format_rate(*t)}" }
                        }
                    }
                })}
                {x_labels.iter().map(|i| {
                    let anchor = if *i == 0 { "start" } else if *i == n - 1 { "end" } else { "middle" };
                    let label = axis_date(&points, points[*i].date);
                    rsx! { text { key: "{i}", class: "tick", x: "{x(*i)}", y: "{HEIGHT - 8.0}", text_anchor: "{anchor}", "{label}" } }
                })}
                path { class: "area", d: "{area}" }
                if let Some((hx, _, _)) = &tooltip {
                    line { class: "crosshair", x1: "{hx}", x2: "{hx}", y1: "{mt}", y2: "{mt + ph}" }
                }
                path { class: "line", d: "{line}" }
                circle { class: "dot", cx: "{x(n - 1)}", cy: "{y(points[n - 1].rate)}", r: "4" }
                {(0..n).map(|i| {
                    let x0 = x(i) - slot / 2.0;
                    rsx! {
                        rect { key: "{i}", class: "hit", x: "{x0}", y: "{mt}", width: "{slot}", height: "{ph}",
                            onmouseenter: move |_| hover.set(Some(i)) }
                    }
                })}
            }
            if let Some((tx, ty, lines)) = tooltip {
                Tooltip { x: tx, y: ty, width: w, lines }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// One whole split into parts: where the month's money went.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub name: String,
    pub amount: i64,
    pub slot: Option<u8>,
}

pub fn slot_class(slot: Option<u8>) -> String {
    match slot {
        Some(s) => format!("series-{}", s + 1),
        None => "series-other".into(),
    }
}

#[component]
pub fn SegmentedBar(parts: Vec<Part>) -> Element {
    let cur = PESO;
    let mut width = use_width();
    let mut hover = use_signal(|| None::<usize>);
    let total: i64 = parts.iter().map(|p| p.amount).sum();
    let w = width();
    let detail = hover().and_then(|i| parts.get(i)).map(|p| {
        let share = if total > 0 {
            p.amount as f64 / total as f64 * 100.0
        } else {
            0.0
        };
        format!("{}: {} ({share:.0}%)", p.name, cur.format(p.amount))
    });

    rsx! {
        div {
            class: "segbar-wrap",
            onresize: move |e| if let Ok(s) = e.get_content_box_size() { width.set(s.width) },
            div {
                class: "segbar",
                role: "img",
                "aria-label": "Share of spending by category",
                onmouseleave: move |_| hover.set(None),
                {parts.iter().enumerate().filter(|(_, p)| p.amount > 0).map(|(i, p)| {
                    let share = p.amount as f64 / total.max(1) as f64;
                    let label = format!("{:.0}%", share * 100.0);
                    // Print the share only when it fits with padding on both sides.
                    let fits = share * w > label.len() as f64 * 7.5 + 16.0;
                    let class = slot_class(p.slot);
                    let name = p.name.clone();
                    let amount = cur.format(p.amount);
                    rsx! {
                        div {
                            key: "{i}",
                            class: "seg {class}",
                            style: "flex-grow: {p.amount}",
                            tabindex: "0",
                            "aria-label": "{name}: {amount}, {label}",
                            onmouseenter: move |_| hover.set(Some(i)),
                            onfocus: move |_| hover.set(Some(i)),
                            onblur: move |_| hover.set(None),
                            if fits { span { "{label}" } }
                        }
                    }
                })}
            }
            p { class: "segbar-detail", "aria-live": "polite",
                {detail.unwrap_or_else(|| "Hover or focus a block for its amount.".to_string())}
            }
        }
    }
}

// ---------------------------------------------------------------------------
// A ring split into parts (the Year page): hover or focus a slice to read it
// in the middle, tap it to pick it.
// ---------------------------------------------------------------------------

/// Smallest arc drawn for a slice, in ring units (the ring is 200 across and
/// about 500 around), so tiny categories stay a visible, tappable sliver.
const MIN_ARC: f64 = 3.0;

#[component]
pub fn Donut(
    parts: Vec<Part>,
    center_label: String,
    center_value: String,
    #[props(default)] center_note: String,
    selected: Signal<Option<usize>>,
    on_pick: EventHandler<usize>,
) -> Element {
    let cur = PESO;
    let mut selected = selected;
    let total: i64 = parts.iter().map(|p| p.amount).sum();
    const R: f64 = 80.0;
    let circumference = 2.0 * std::f64::consts::PI * R;
    // Shares, with tiny ones raised so their arc (after the gap) is at least
    // MIN_ARC, and the rest scaled to fit.
    let gap = if parts.len() > 1 { 1.5 } else { 0.0 };
    let min_share = (MIN_ARC + gap) / circumference;
    let raw: Vec<f64> = parts.iter().map(|p| (p.amount as f64 / total.max(1) as f64).max(min_share)).collect();
    let sum: f64 = raw.iter().sum::<f64>().max(f64::EPSILON);
    let mut start = 0.0;
    let slices: Vec<(usize, f64, f64)> = raw
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let len = r / sum * circumference;
            let slice = (i, start, (len - gap).max(MIN_ARC));
            start += len;
            slice
        })
        .collect();
    let picked = selected().filter(|i| *i < parts.len());
    let (label, value, note) = match picked.and_then(|i| parts.get(i)) {
        Some(p) => (
            p.name.clone(),
            cur.format(p.amount),
            format!("{:.1}% of the total", p.amount as f64 / total.max(1) as f64 * 100.0),
        ),
        None => (center_label, center_value, center_note),
    };
    rsx! {
        div { class: "donut",
            svg {
                view_box: "0 0 200 200",
                role: "img",
                "aria-label": "Spending by category",
                onmouseleave: move |_| selected.set(None),
                circle { class: "donut-track", cx: "100", cy: "100", r: "{R}" }
                g { transform: "rotate(-90 100 100)",
                    {slices.into_iter().map(|(i, offset, len)| {
                        let p = &parts[i];
                        let class = format!(
                            "donut-slice {}{}",
                            slot_class(p.slot),
                            if picked.is_some_and(|s| s != i) { " dim" } else { "" }
                        );
                        let aria = format!(
                            "{}: {}, {:.1}%",
                            p.name,
                            cur.format(p.amount),
                            p.amount as f64 / total.max(1) as f64 * 100.0
                        );
                        rsx! {
                            circle {
                                key: "{i}",
                                class: "{class}",
                                cx: "100", cy: "100", r: "{R}",
                                stroke_dasharray: "{len} {circumference - len}",
                                stroke_dashoffset: "{-offset}",
                                tabindex: "0",
                                role: "button",
                                "aria-label": "{aria}",
                                onmouseenter: move |_| selected.set(Some(i)),
                                onfocus: move |_| selected.set(Some(i)),
                                onblur: move |_| selected.set(None),
                                onclick: move |_| on_pick.call(i),
                                onkeydown: move |e: KeyboardEvent| if e.key() == Key::Enter { on_pick.call(i) },
                            }
                        }
                    })}
                }
            }
            div { class: "donut-center", "aria-live": "polite",
                span { class: "donut-label", "{label}" }
                span { class: "donut-value", "{value}" }
                if !note.is_empty() {
                    span { class: "donut-note", "{note}" }
                }
            }
        }
    }
}
