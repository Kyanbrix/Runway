use dioxus::prelude::*;
use finance_core::{AccountKind, AccountToUse, CardToUse, CardUse, MonthSummary, MonthTiming, PESO, SpendToday, TxKind};

use crate::components::charts::{ChartCard, DailyBars, PaceLine, Part, SegmentedBar, slot_class};
use crate::components::icons::{Icon, Svg};
use crate::components::leprechaun::Leprechaun;
use crate::components::salary::SalaryQuestion;
use crate::components::widgets::MonthHead;
use crate::pages::transactions::TxRow;
use crate::store::{Editor, Page, use_store};

/// Categories beyond this many fold into one "Everything else" block.
const MAX_PARTS: usize = 6;

#[component]
pub fn Overview() -> Element {
    let store = use_store();
    let mut editor = store.editor;
    let today = (store.today)();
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
    let this_month = matches!(s.timing, MonthTiming::Current { .. });
    let shown = s.elapsed_days() as usize;
    let allowance_ref = s.planned_daily();
    let day_to_day = s.day_to_day();
    let has_one_offs = s.large_spent() > 0;
    let has_spending = s.expense_count > 0;
    let cumulative = s.cumulative();
    let even_pace = s.even_pace();

    rsx! {
        div { class: "page",
            div { class: "lucky",
                MonthHead { title: "Overview" }
                if this_month {
                    Leprechaun { today }
                }
            }

            SalaryQuestion {}
            Hero { summary: s.clone() }

            dl { class: "figures",
                Figure { label: "Money in", value: cur.format_whole(s.income()),
                    note: if s.extra_income > 0 { format!("Pay + {} extra", cur.format_whole(s.extra_income)) } else { "Your pay".to_string() } }
                Figure { label: "Spent", value: cur.format_whole(s.spent),
                    note: format!("{} purchases", s.expense_count) }
                Figure { label: if matches!(s.timing, MonthTiming::Past) { "Kept" } else { "Not spent yet" }, value: cur.format_whole(s.net()),
                    note: if s.loan_payments > 0 {
                        format!("After {} for loans. Aim to save {}", cur.format_whole(s.loan_payments), cur.format_whole(s.savings_target()))
                    } else {
                        format!("Aim to save {}", cur.format_whole(s.savings_target()))
                    }, negative: s.net() < 0 }
                if this_month {
                    Figure { label: "Heading for", value: cur.format_whole(s.projected_spend()),
                        note: match s.projected_spend() - s.spendable() {
                            over if over >= 100 => format!("{} over plan", cur.format_whole(over)),
                            _ => "Within plan".to_string(),
                        },
                        negative: s.projected_spend() - s.spendable() >= 100 && has_spending }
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

/// Can I spend today, with which money, and what to watch (this month); how
/// the month went or is planned (other months).
#[component]
fn Hero(summary: MonthSummary) -> Element {
    let store = use_store();
    let cur = PESO;
    let s = &summary;
    let spend = use_memo(move || SpendToday::compute(&store.data.read(), (store.today)()));

    if matches!(s.timing, MonthTiming::Current { .. }) {
        return rsx! {
            section { class: "hero today", "aria-label": "Can I spend today?",
                TodayAnswer { spend: spend() }
                if spend.read().has_plan {
                    MoneyToUse { spend: spend() }
                    MonthBar { summary: summary.clone(), over_plan: spend.read().over_plan }
                    Advice { spend: spend() }
                }
            }
        };
    }
    let (kicker, figure, note, negative) = if s.timing == MonthTiming::Past {
        (
            if s.net() >= 0 { format!("Kept from {}", s.month.name()) } else { format!("Short in {}", s.month.name()) },
            s.net().abs(),
            format!("Spent {} of {} income", cur.format_whole(s.spent), cur.format_whole(s.income())),
            s.net() < 0,
        )
    } else {
        (s.month.label(), s.spendable(), "Planned spending for the month".to_string(), false)
    };
    rsx! {
        section { class: "hero", "aria-label": "Month at a glance",
            div { class: "hero-figure-block",
                p { class: "hero-kicker", "{kicker}" }
                p { class: if negative { "hero-figure negative" } else { "hero-figure" }, "{cur.format_whole(figure)}" }
                p { class: "hero-note", "{note}" }
            }
            if s.spendable() > 0 {
                MonthBar { summary: summary.clone(), over_plan: 0 }
            }
        }
    }
}

#[component]
fn TodayAnswer(spend: SpendToday) -> Element {
    let store = use_store();
    if !spend.has_plan {
        return rsx! {
            div { class: "hero-figure-block",
                p { class: "hero-kicker", "Can I spend today?" }
                p { class: "today-answer", "No plan yet" }
                p { class: "hero-note", "Add your take-home pay and Runway will tell you what you can spend each day." }
                button { class: "btn link on-dark", onclick: move |_| store.go(Page::Settings), "Open Settings" }
            }
        };
    }
    rsx! {
        div { class: "hero-figure-block",
            p { class: "hero-kicker", "Can I spend today?" }
            p { class: if spend.can_spend() { "today-answer" } else { "today-answer negative" }, {spend.headline(PESO)} }
            p { class: "hero-note", {spend.detail(PESO)} }
        }
    }
}

/// Every account and credit card, with whether to pay with it and why.
#[component]
fn MoneyToUse(spend: SpendToday) -> Element {
    // Balances the user keeps themselves: say how old the oldest one is.
    let set_on = {
        let store = use_store();
        let data = store.data.read();
        data.debit_accounts.iter().map(|a| a.balance_date).min().filter(|_| data.balances_fixed())
    };
    let cur = PESO;
    let day = |d: chrono::NaiveDate| d.format("%b %-d").to_string();
    let best = spend.best_account().map(|a| a.id);
    if spend.accounts.is_empty() && spend.cards.is_empty() {
        return rsx! {};
    }
    let account_note = move |a: &AccountToUse| match a.kept.as_slice() {
        [] => format!("{} free to spend", cur.format_whole(a.free)),
        [k] => format!("{} free. {} is for {}, due {}", cur.format_whole(a.free), cur.format_whole(k.amount), k.name, day(k.due)),
        many => {
            let kept = many.iter().map(|k| k.amount).sum();
            format!("{} free. {} is for {} bills", cur.format_whole(a.free), cur.format_whole(kept), many.len())
        }
    };
    let card_note = move |c: &CardToUse| match c.verdict {
        CardUse::Fine if c.owed == 0 => "Nothing owed".to_string(),
        CardUse::Fine => format!("You owe {}, and your accounts can pay it", cur.format_whole(c.owed)),
        CardUse::Overdue => format!("{} was due {}. Pay it first", cur.format_whole(c.bill), day(c.due)),
        CardUse::NearLimit => "Almost at its limit".to_string(),
        CardUse::NotCovered if c.owed == 0 => "Your accounts can't pay for more on credit".to_string(),
        CardUse::NotCovered => format!("You owe {}. Your accounts can't cover more on credit", cur.format_whole(c.owed)),
    };
    rsx! {
        div { class: "today-money",
            h2 { class: "hero-kicker", "Which money to use" }
            ul {
                for a in spend.accounts {
                    MoneyRow {
                        key: "{a.id}",
                        kind: if a.kind == AccountKind::EWallet { "E-wallet" } else { "Debit" },
                        verdict: if best == Some(a.id) { "Use this first" } else if a.free >= 100 { "OK" } else { "Don't use" },
                        ok: a.free >= 100,
                        note: account_note(&a),
                        name: a.name,
                    }
                }
                for c in spend.cards {
                    MoneyRow {
                        key: "{c.id}",
                        kind: if c.pay_later { "Pay later" } else { "Credit" },
                        verdict: if c.verdict == CardUse::Fine { "OK" } else { "Don't use" },
                        ok: c.verdict == CardUse::Fine,
                        note: card_note(&c),
                        name: c.name,
                    }
                }
            }
            if let Some(date) = set_on {
                p { class: "money-note", "Uses the balances you set, the oldest from {day(date)}. Update them when they change." }
            }
        }
    }
}

#[component]
fn MoneyRow(name: String, kind: String, verdict: String, ok: bool, note: String) -> Element {
    rsx! {
        li { class: if ok { "money-row" } else { "money-row no" },
            Svg { icon: if ok { Icon::Check } else { Icon::Close }, size: 18 }
            div {
                p { class: "money-name", "{name} " span { class: "money-kind", "{kind}" } }
                p { class: "money-note", "{note}" }
            }
            span { class: "money-verdict", "{verdict}" }
        }
    }
}

/// How much of the month's plan is used.
#[component]
fn MonthBar(summary: MonthSummary, over_plan: i64) -> Element {
    let cur = PESO;
    let s = &summary;
    let used = (s.progress().0 * 100.0).clamp(0.0, 100.0);
    let (state, label) = match s.timing {
        MonthTiming::Future => ("ok", "Not started"),
        _ if s.remaining() < 0 => ("overspent", "Over plan"),
        _ if over_plan >= 100 => ("over", "Heading over plan"),
        _ => ("ok", "Within plan"),
    };
    let day_label = match s.timing {
        MonthTiming::Current { today } => format!("Day {today} of {}", s.days()),
        MonthTiming::Past => "Month ended".to_string(),
        MonthTiming::Future => String::new(),
    };
    let left = if s.remaining() >= 0 {
        format!("{} left", cur.format_whole(s.remaining()))
    } else {
        format!("{} over", cur.format_whole(-s.remaining()))
    };
    rsx! {
        div { class: "pace",
            div { class: "pace-top",
                span { class: "pace-state {state}",
                    Svg { icon: if state == "ok" { Icon::Check } else { Icon::Alert }, size: 16 }
                    "{label}"
                }
                span { class: "pace-day", "{day_label}" }
            }
            div {
                class: "pace-track {state}",
                role: "meter",
                "aria-valuemin": "0",
                "aria-valuemax": "100",
                "aria-valuenow": "{used:.0}",
                "aria-label": "Share of this month's plan spent",
                div { class: "pace-fill", style: "width: {used}%" }
            }
            div { class: "pace-foot",
                span { "{cur.format_whole(s.spent)} spent of the month's {cur.format_whole(s.spendable())}" }
                span { "{left}" }
            }
        }
    }
}

/// The AI's advice for the day, or Runway's own while there's none that fits
/// the current figures.
#[component]
fn Advice(spend: SpendToday) -> Element {
    let store = use_store();
    // Once a day by itself, when the first sync is done.
    use_effect(move || {
        let _ = ((store.today)(), (store.auth)());
        if !store.syncing() {
            store.want_advice(false);
        }
    });
    let figures = use_memo(move || finance_core::ai::snapshot(&store.data.read(), (store.today)()));
    let from_ai = (store.advice)().filter(|a| a.holds(&figures.read(), &spend, (store.today)()));
    let busy = (store.advice_busy)();
    let in_app = (store.auth)().is_some_and(|a| a.signed_in);
    rsx! {
        div { class: "today-advice", "aria-live": "polite",
            p { class: "advice-label",
                Svg { icon: Icon::Sparkle, size: 16 }
                if from_ai.is_some() { "AI advice" } else { "Advice" }
                if busy { span { class: "advice-busy", "AI is thinking…" } }
            }
            p { class: "advice-text",
                {from_ai.map(|a| a.text).unwrap_or_else(|| spend.advice(PESO))}
            }
            if in_app {
                p { class: "advice-note", "Once a day, your totals go to OpenAI for this advice. Notes are never sent." }
            }
        }
    }
}
