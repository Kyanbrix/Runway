//! Debit cards (money you have), credit cards (limits, statements, due dates)
//! and savings accounts.

use chrono::NaiveDate;
use dioxus::prelude::*;
use finance_core::{
    PESO,
    Bill, BillStatus, CardInput, CardStatus, DebitInput, DebitStatus, HEALTHY_UTILIZATION, SavingsStatus,
    TxKind, YearMonth, bill_waiting_on, card_bills, card_statuses, cents_to_input, debit_statuses, parse_amount, savings_statuses,
};

use crate::components::icons::{Icon, Svg};
use crate::components::widgets::Modal;
use crate::store::{ConfirmAction, Editor, use_store};

#[derive(Clone, Copy, PartialEq)]
enum Dialog {
    Card(Option<u64>),
    Savings(Option<u64>),
    Debit(Option<u64>),
    DebitBalance(u64),
}

pub fn due_phrase(days: i64) -> String {
    match days {
        0 => "today".into(),
        1 => "tomorrow".into(),
        n => format!("in {n} days"),
    }
}

#[component]
pub fn Accounts() -> Element {
    let store = use_store();
    let mut dialog = use_signal(|| None::<Dialog>);
    let today = (store.today)();
    let month = (store.month)();
    let data = store.data.read();
    let cards: Vec<(CardStatus, Vec<Bill>)> = card_statuses(&data, today, YearMonth::of(today))
        .into_iter()
        .zip(data.cards.iter().map(|c| card_bills(&data, c, today)))
        .collect();
    let savings = savings_statuses(&data, month);
    let debits = debit_statuses(&data, today, month);
    drop(data);
    let cur = PESO;
    let owed: i64 = cards.iter().map(|(c, _)| c.balance).sum();
    let limit: i64 = cards.iter().map(|(c, _)| c.limit).sum();
    let saved: i64 = savings.iter().map(|a| a.balance).sum();
    let in_debit: i64 = debits.iter().map(|a| a.balance).sum();
    let have = in_debit + saved - owed;
    // Credit-card bills that are billed and waiting to be paid (or overdue).
    let to_pay: Vec<(u64, String, i64, NaiveDate)> = cards
        .iter()
        .filter_map(|(c, _)| {
            let overdue = c.overdue.map(|(_, u)| u).unwrap_or(0);
            let billed = if c.statement_open { 0 } else { c.amount_due };
            let amount = overdue + billed;
            (amount > 0).then(|| (c.card_id, c.name.clone(), amount, c.overdue.map(|(d, _)| d).unwrap_or(c.next_due)))
        })
        .collect();
    let bills_total: i64 = to_pay.iter().map(|b| b.2).sum();
    let mut editor = store.editor;

    rsx! {
        div { class: "page",
            h1 { class: "page-title", "Cards & savings" }
            p { class: "page-lede",
                "Card purchases count as spending the day you make them. Paying the card later moves money, it doesn't spend it twice."
            }

            dl { class: "figures",
                div { class: "figure",
                    dt { "In debit cards" }
                    dd {
                        span { class: "figure-value", "{cur.format_whole(in_debit)}" }
                        span { class: "figure-note", "Ready to spend or pay bills" }
                    }
                }
                div { class: "figure",
                    dt { "Owed on credit cards" }
                    dd {
                        span { class: "figure-value", "{cur.format_whole(owed)}" }
                        if limit > 0 {
                            span { class: "figure-note", "of {cur.format_whole(limit)} total limit" }
                        }
                    }
                }
                div { class: "figure",
                    dt { "In savings" }
                    dd { span { class: "figure-value", "{cur.format_whole(saved)}" } }
                }
                div { class: if have < 0 { "figure negative" } else { "figure" },
                    dt { "What you have" }
                    dd {
                        span { class: "figure-value",
                            if have < 0 { "−{cur.format_whole(-have)}" } else { "{cur.format_whole(have)}" }
                        }
                        span { class: "figure-note", "Debit and savings minus card debt" }
                    }
                }
            }

            section { class: "panel account-section",
                header { class: "panel-head",
                    div {
                        h2 { class: "panel-title", "Debit cards" }
                        p { class: "panel-sub", "Money you already have. Pay your credit card bills from here, in full, so you never pay interest." }
                    }
                    button { class: "btn ghost section-add", "aria-label": "Add debit card", onclick: move |_| dialog.set(Some(Dialog::Debit(None))),
                        Svg { icon: Icon::Plus, size: 16 }
                        span { class: "wide-only", "Add debit card" }
                        span { class: "narrow-only", "Add" }
                    }
                }
                if debits.is_empty() {
                    div { class: "empty",
                        Svg { icon: Icon::Wallet, size: 28 }
                        p { "Add your debit card or bank account to see what you can spend, where your salary lands, and whether it covers your credit card bills." }
                        button { class: "btn primary", onclick: move |_| dialog.set(Some(Dialog::Debit(None))), "Add a debit card" }
                    }
                } else {
                    if bills_total > 0 {
                        div { class: if in_debit >= bills_total { "cover-note ok" } else { "cover-note short" },
                            Svg { icon: if in_debit >= bills_total { Icon::Check } else { Icon::Alert }, size: 18 }
                            div {
                                p { class: "cover-title",
                                    if in_debit >= bills_total {
                                        "Your debit cards can pay all {cur.format(bills_total)} of credit card bills"
                                    } else {
                                        "Your debit cards are {cur.format(bills_total - in_debit)} short of the credit card bills"
                                    }
                                }
                                p { class: "cover-detail",
                                    {to_pay.iter().map(|(_, name, amount, due)| format!("{name} {} by {}", cur.format(*amount), due.format("%b %-d"))).collect::<Vec<_>>().join(", ")}
                                    if in_debit >= bills_total {
                                        ". You'd still have {cur.format_whole(in_debit - bills_total)} after paying in full."
                                    } else {
                                        ". Pay the earliest bill first and use your next payday for the rest."
                                    }
                                }
                            }
                            if let Some((card, ..)) = to_pay.first().cloned() {
                                button {
                                    class: "btn primary small",
                                    onclick: move |_| editor.set(Some(Editor::Transfer { kind: TxKind::CardPayment, account: Some(card), goal: None })),
                                    "Pay a bill"
                                }
                            }
                        }
                    }
                    div { class: "account-grid",
                        for a in debits {
                            DebitTile {
                                key: "{a.account_id}",
                                status: a,
                                on_edit: move |id| dialog.set(Some(Dialog::Debit(Some(id)))),
                                on_balance: move |id| dialog.set(Some(Dialog::DebitBalance(id))),
                            }
                        }
                    }
                }
            }

            section { class: "panel account-section",
                header { class: "panel-head",
                    div {
                        h2 { class: "panel-title", "Credit cards" }
                        p { class: "panel-sub", "Keep each card under 30% of its limit and pay the full statement by the due date." }
                    }
                    button { class: "btn ghost section-add", "aria-label": "Add card", onclick: move |_| dialog.set(Some(Dialog::Card(None))),
                        Svg { icon: Icon::Plus, size: 16 }
                        span { class: "wide-only", "Add card" }
                        span { class: "narrow-only", "Add" }
                    }
                }
                if cards.is_empty() {
                    div { class: "empty",
                        Svg { icon: Icon::Card, size: 28 }
                        p { "Add your credit cards to track what you owe, your limits and when each bill is due." }
                        button { class: "btn primary", onclick: move |_| dialog.set(Some(Dialog::Card(None))), "Add a card" }
                    }
                } else {
                    div { class: "account-grid",
                        for (c, bills) in cards {
                            CardTile { key: "{c.card_id}", status: c, bills, today, on_edit: move |id| dialog.set(Some(Dialog::Card(Some(id)))) }
                        }
                    }
                }
            }

            section { class: "panel account-section",
                header { class: "panel-head",
                    div {
                        h2 { class: "panel-title", "Savings" }
                        p { class: "panel-sub", "Move your savings goal out on payday, before it gets spent." }
                    }
                    button { class: "btn ghost section-add", "aria-label": "Add savings account", onclick: move |_| dialog.set(Some(Dialog::Savings(None))),
                        Svg { icon: Icon::Plus, size: 16 }
                        span { class: "wide-only", "Add savings account" }
                        span { class: "narrow-only", "Add" }
                    }
                }
                if savings.is_empty() {
                    div { class: "empty",
                        Svg { icon: Icon::PiggyBank, size: 28 }
                        p { "Add your savings account to track deposits and see your goals fill up." }
                        button { class: "btn primary", onclick: move |_| dialog.set(Some(Dialog::Savings(None))), "Add savings account" }
                    }
                } else {
                    div { class: "account-grid",
                        for a in savings {
                            SavingsTile { key: "{a.account_id}", status: a, on_edit: move |id| dialog.set(Some(Dialog::Savings(Some(id)))) }
                        }
                    }
                }
            }
        }

        match dialog() {
            Some(Dialog::Card(id)) => rsx! { CardDialog { id, on_close: move |_| dialog.set(None) } },
            Some(Dialog::Savings(id)) => rsx! { SavingsDialog { id, on_close: move |_| dialog.set(None) } },
            Some(Dialog::Debit(id)) => rsx! { DebitDialog { id, on_close: move |_| dialog.set(None) } },
            Some(Dialog::DebitBalance(id)) => rsx! { DebitBalanceDialog { id, on_close: move |_| dialog.set(None) } },
            None => rsx! {},
        }
    }
}

/// "in 3 days", "2 days ago", "today", "tomorrow" or "yesterday".
fn relative_day(days: i64) -> String {
    match days {
        0 => "today".into(),
        1 => "tomorrow".into(),
        -1 => "yesterday".into(),
        n if n > 0 => format!("in {n} days"),
        n => format!("{} days ago", -n),
    }
}

/// "Jan 15", with the year only when the date is over six months away.
fn bill_date(d: NaiveDate, today: NaiveDate) -> String {
    // The year only matters when the date is far enough away to be ambiguous.
    if (d - today).num_days().abs() <= 183 { d.format("%b %-d").to_string() } else { d.format("%b %-d, %Y").to_string() }
}

/// The bill to show first: an overdue one, else the nearest one waiting to be
/// paid, else the open cycle.
fn default_bill(bills: &[Bill]) -> Option<&Bill> {
    bills
        .iter()
        .find(|b| b.status == BillStatus::Overdue)
        .or_else(|| bills.iter().rev().find(|b| b.status == BillStatus::Unpaid))
        .or_else(|| bills.iter().find(|b| b.status == BillStatus::Open))
        .or(bills.first())
}

fn bill_option(b: &Bill, today: NaiveDate) -> String {
    let due = bill_date(b.due, today);
    let billed = bill_date(b.billing_date, today);
    if b.opening_balance {
        format!("Due {due} (balance when added)")
    } else if b.status == BillStatus::Open {
        format!("Due {due} (bills on {billed})")
    } else {
        format!("Due {due} (billed {billed})")
    }
}

fn bill_tag(status: BillStatus) -> &'static str {
    match status {
        BillStatus::Open => "tag ok",
        BillStatus::Unpaid => "tag warning",
        BillStatus::Paid => "tag good",
        BillStatus::Overdue => "tag critical",
        BillStatus::PaidLate => "tag",
    }
}

fn purchase_count(n: usize) -> String {
    match n {
        0 => "no purchases".into(),
        1 => "1 purchase".into(),
        n => format!("{n} purchases"),
    }
}

/// One plain-language sentence or two explaining a bill.
fn bill_sentence(b: &Bill, today: NaiveDate) -> String {
    let cur = PESO;
    let start = bill_date(b.period_start, today);
    let billed_on = bill_date(b.billing_date, today);
    let due = bill_date(b.due, today);
    let mut text = if b.opening_balance {
        format!("This bill is the {} that was billed and still unpaid when you added the card.", cur.format(b.billed))
    } else if b.status == BillStatus::Open {
        format!(
            "Purchases from {start} to {billed_on} go on this bill. It's {} so far and will be due {due}.",
            cur.format(b.billed)
        )
    } else {
        format!("Purchases from {start} to {billed_on} were billed on {billed_on}.")
    };
    if b.from_before > 0 {
        text.push_str(&format!(" It includes the {} you owed when you added the card.", cur.format(b.from_before)));
    }
    let carried = b.carried_over();
    if carried > 0 {
        text.push_str(&format!(" It includes {} left over from earlier bills.", cur.format(carried)));
    }
    let next = match b.status {
        BillStatus::Open => String::new(),
        BillStatus::Unpaid if b.paid() > 0 => {
            format!("Pay the remaining {} by {due} to avoid interest.", cur.format(b.left))
        }
        BillStatus::Unpaid => format!("Pay {} by {due} to avoid interest.", cur.format(b.left)),
        BillStatus::Paid if b.billed == 0 => "Nothing was owed on this bill.".into(),
        BillStatus::Paid => "You paid it in full by the due date.".into(),
        BillStatus::Overdue => format!(
            "It was due {due} and {} is still unpaid, so interest and a late fee may apply. Pay it as soon as you can.",
            cur.format(b.left)
        ),
        BillStatus::PaidLate => {
            format!("It was paid in full, but after the {due} due date, so interest may have been charged.")
        }
    };
    if !next.is_empty() {
        text.push(' ');
        text.push_str(&next);
    }
    text
}

#[component]
fn BillDetails(bills: Vec<Bill>, today: NaiveDate) -> Element {
    let mut picked = use_signal(|| None::<NaiveDate>);
    let Some(b) = picked()
        .and_then(|due| bills.iter().find(|b| b.due == due))
        .or_else(|| default_bill(&bills))
        .cloned()
    else {
        return rsx! {};
    };
    let cur = PESO;
    let open = b.status == BillStatus::Open;
    let billed_on = bill_date(b.billing_date, today);
    let billed_when = relative_day((b.billing_date - today).num_days());
    let due = bill_date(b.due, today);
    let due_when = relative_day((b.due - today).num_days());
    let sentence = bill_sentence(&b, today);
    let selected = b.due;

    rsx! {
        div { class: "bill",
            div { class: "bill-head",
                label { class: "field bill-pick",
                    span { class: "field-label", "Bill" }
                    select {
                        onchange: move |e| picked.set(NaiveDate::parse_from_str(&e.value(), "%Y-%m-%d").ok()),
                        for o in bills.iter() {
                            option {
                                key: "{o.due}",
                                value: "{o.due.format(\"%Y-%m-%d\")}",
                                selected: o.due == selected,
                                "{bill_option(o, today)}"
                            }
                        }
                    }
                }
                span { class: "{bill_tag(b.status)}", "{b.status.label()}" }
            }
            dl { class: "account-facts",
                div {
                    dt { "Billing date" }
                    dd { "{billed_on} " span { class: "muted", "({billed_when})" } }
                }
                div {
                    dt { "Due date" }
                    dd { "{due} " span { class: "muted", "({due_when})" } }
                }
                if !b.opening_balance {
                    div {
                        dt { "Purchases" }
                        dd { "{cur.format(b.purchases)} " span { class: "muted", "({purchase_count(b.purchase_count)})" } }
                    }
                }
                div {
                    dt { if open { "Bill so far" } else { "Billed" } }
                    dd { "{cur.format(b.billed)}" }
                }
                if !open {
                    div {
                        dt { "Paid" }
                        dd {
                            "{cur.format(b.paid())}"
                            if b.paid_late > 0 {
                                " "
                                span { class: "muted", "({cur.format(b.paid_late)} late)" }
                            }
                        }
                    }
                    div {
                        dt { "Left to pay" }
                        dd { class: if b.status == BillStatus::Overdue { "negative" } else { "" },
                            "{cur.format(b.left)}"
                        }
                    }
                }
            }
            p { class: "bill-note", "{sentence}" }
        }
    }
}

#[component]
fn CardTile(status: CardStatus, bills: Vec<Bill>, today: NaiveDate, on_edit: EventHandler<u64>) -> Element {
    let store = use_store();
    let mut editor = store.editor;
    let cur = PESO;
    let c = status;
    let id = c.card_id;
    let pct = (c.utilization * 100.0).round();
    let state = if c.utilization >= 0.9 {
        "critical"
    } else if c.utilization > HEALTHY_UTILIZATION {
        "warning"
    } else {
        "ok"
    };
    let healthy_at = HEALTHY_UTILIZATION * 100.0;
    let name = c.name.clone();

    rsx! {
        article { class: "account-tile",
            header { class: "account-head",
                span { class: "account-icon", Svg { icon: Icon::Card, size: 18 } }
                h3 { "{c.name}" }
                button { class: "icon-btn", "aria-label": "Edit {c.name}", onclick: move |_| on_edit.call(id),
                    Svg { icon: Icon::Pencil, size: 16 }
                }
            }
            if let Some((date, unpaid)) = c.overdue {
                p { class: "inline-alert critical", role: "alert",
                    Svg { icon: Icon::AlertOctagon, size: 16 }
                    "{cur.format(unpaid)} was due {date.format(\"%b %-d\")}. Pay it as soon as you can."
                }
            }
            div { class: "account-balance",
                span { class: "big-figure", "{cur.format(c.balance)}" }
                span { class: "muted", "owed of {cur.format_whole(c.limit)}" }
            }
            div { class: "util",
                div { class: "meter {state}",
                    div { class: "meter-fill", style: "width: {(c.utilization * 100.0).clamp(0.0, 100.0)}%" }
                    span { class: "util-mark", style: "left: {healthy_at}%", title: "30% of the limit" }
                }
                div { class: "util-foot",
                    span { "{pct:.0}% used" }
                    span { "{cur.format_whole(c.available)} available" }
                }
            }
            BillDetails { bills, today }
            dl { class: "account-facts",
                div {
                    dt { "Bought this month" }
                    dd { "{cur.format(c.month_purchases)}" }
                }
                if c.monthly_interest > 0 {
                    div {
                        dt { "Interest if unpaid" }
                        dd { "≈ {cur.format_whole(c.monthly_interest)} a month" }
                    }
                }
            }
            div { class: "button-row",
                button {
                    class: if (c.amount_due > 0 && !c.statement_open) || c.overdue.is_some() { "btn primary small" } else { "btn ghost small" },
                    onclick: move |_| editor.set(Some(Editor::Transfer { kind: TxKind::CardPayment, account: Some(id), goal: None })),
                    "Record payment"
                }
                button {
                    class: "btn ghost small danger-text push-left",
                    onclick: move |_| store.ask(
                        &format!("Remove {name}?"),
                        "Its payments are deleted. Purchases made with it stay in your spending, marked as cash.",
                        "Remove card",
                        ConfirmAction::DeleteCard(id),
                    ),
                    "Remove"
                }
            }
        }
    }
}

#[component]
fn SavingsTile(status: SavingsStatus, on_edit: EventHandler<u64>) -> Element {
    let store = use_store();
    let mut editor = store.editor;
    let cur = PESO;
    let a = status;
    let id = a.account_id;
    let name = a.name.clone();
    let net = a.deposited - a.withdrawn;
    rsx! {
        article { class: "account-tile",
            header { class: "account-head",
                span { class: "account-icon savings", Svg { icon: Icon::PiggyBank, size: 18 } }
                h3 { "{a.name}" }
                button { class: "icon-btn", "aria-label": "Edit {a.name}", onclick: move |_| on_edit.call(id),
                    Svg { icon: Icon::Pencil, size: 16 }
                }
            }
            div { class: "account-balance",
                span { class: "big-figure", "{cur.format(a.balance)}" }
                span { class: "muted", "balance" }
            }
            dl { class: "account-facts",
                div {
                    dt { "Put in this month" }
                    dd { "{cur.format(a.deposited)}" }
                }
                div {
                    dt { "Taken out this month" }
                    dd { "{cur.format(a.withdrawn)}" }
                }
                div {
                    dt { "Net this month" }
                    dd { class: if net < 0 { "negative" } else { "" },
                        if net < 0 { "−{cur.format(-net)}" } else { "+{cur.format(net)}" }
                    }
                }
            }
            div { class: "button-row",
                button {
                    class: "btn primary small",
                    onclick: move |_| editor.set(Some(Editor::Transfer { kind: TxKind::SavingsDeposit, account: Some(id), goal: None })),
                    "Put in"
                }
                button {
                    class: "btn ghost small",
                    onclick: move |_| editor.set(Some(Editor::Transfer { kind: TxKind::SavingsWithdrawal, account: Some(id), goal: None })),
                    "Take out"
                }
                button {
                    class: "btn ghost small danger-text push-left",
                    onclick: move |_| store.ask(
                        &format!("Remove {name}?"),
                        "Its deposits and withdrawals are deleted, and goals lose the money saved through it.",
                        "Remove account",
                        ConfirmAction::DeleteSavings(id),
                    ),
                    "Remove"
                }
            }
        }
    }
}

fn day_options() -> impl Iterator<Item = u8> {
    1..=31
}

/// How much of an already-billed statement was unpaid when a card was added.
#[derive(Clone, Copy, PartialEq)]
enum Unpaid {
    None,
    All,
    Part,
}

#[component]
fn CardDialog(id: Option<u64>, on_close: EventHandler<()>) -> Element {
    let store = use_store();
    let today = (store.today)();
    let existing = id.and_then(|id| store.data.peek().card(id).cloned());
    let mut name = use_signal(|| existing.as_ref().map(|c| c.name.clone()).unwrap_or_default());
    let mut limit = use_signal(|| existing.as_ref().map(|c| cents_to_input(c.limit)).unwrap_or_default());
    let mut due_day = use_signal(|| existing.as_ref().map(|c| c.due_day).unwrap_or(15));
    let mut statement_day = use_signal(|| existing.as_ref().and_then(|c| c.statement_day));
    let mut apr = use_signal(|| {
        existing
            .as_ref()
            .filter(|c| c.apr_bps > 0)
            .map(|c| format!("{}", c.apr_bps as f64 / 100.0))
            .unwrap_or_default()
    });
    let mut owed = use_signal(|| {
        existing.as_ref().map(|c| cents_to_input(c.opening_balance)).unwrap_or_default()
    });
    let opening_date = existing.as_ref().map(|c| c.opening_date).unwrap_or(today);
    // How much of the bill that was already out when the card was added is unpaid.
    let mut unpaid = use_signal(|| {
        existing.as_ref().map(|c| match c.opening_billed {
            Some(0) => Unpaid::None,
            Some(v) if v < c.opening_balance => Unpaid::Part,
            _ => Unpaid::All,
        })
    });
    let mut unpaid_part = use_signal(|| {
        existing
            .as_ref()
            .and_then(|c| c.opening_billed.filter(|v| *v > 0 && *v < c.opening_balance))
            .map(cents_to_input)
            .unwrap_or_default()
    });
    let mut error = use_signal(|| None::<String>);
    let cur = PESO;
    let title = if id.is_some() { "Edit card" } else { "Add credit card" };
    let waiting = bill_waiting_on(due_day(), statement_day(), opening_date);
    let owed_now = parse_amount(&owed()).unwrap_or(0);
    let ask_unpaid = waiting.filter(|_| owed_now > 0);

    let mut submit = move || {
        let Ok(limit_c) = parse_amount(&limit()) else {
            return error.set(Some("Enter the credit limit, e.g. 50000.".into()));
        };
        let owed_c = if owed().trim().is_empty() {
            0
        } else {
            match parse_amount(&owed()) {
                Ok(v) => v,
                Err(e) => return error.set(Some(e.to_string())),
            }
        };
        let apr_bps = if apr().trim().is_empty() {
            0
        } else {
            match apr().trim().trim_end_matches('%').parse::<f64>() {
                Ok(v) if (0.0..=200.0).contains(&v) => (v * 100.0).round() as u32,
                _ => return error.set(Some("Interest rate should be a yearly percentage, like 24.".into())),
            }
        };
        let opening_billed = match bill_waiting_on(due_day(), statement_day(), opening_date).filter(|_| owed_c > 0) {
            None => None,
            Some((_, due)) => match unpaid() {
                None => {
                    return error.set(Some(format!(
                        "Tell Runway how much of the bill due {} is still unpaid.",
                        due.format("%b %-d")
                    )));
                }
                Some(Unpaid::None) => Some(0),
                Some(Unpaid::All) => Some(owed_c),
                Some(Unpaid::Part) => match parse_amount(&unpaid_part()) {
                    Ok(v) if v <= owed_c => Some(v),
                    Ok(_) => return error.set(Some("The unpaid part can't be more than what you owe.".into())),
                    Err(e) => return error.set(Some(e.to_string())),
                },
            },
        };
        let input = CardInput {
            name: name(),
            limit: limit_c,
            due_day: due_day(),
            statement_day: statement_day(),
            apr_bps,
            opening_balance: owed_c,
            opening_date,
            opening_billed,
        };
        let mut result = Ok(());
        match id {
            Some(id) => store.update(|d| result = d.update_card(id, input)),
            None => store.update(|d| result = d.add_card(input).map(|_| ())),
        }
        match result {
            Ok(()) => {
                on_close.call(());
                store.notify(if id.is_some() { "Card updated." } else { "Card added." }, None);
            }
            Err(e) => error.set(Some(e.to_string())),
        }
    };

    let opening_label = format_date(opening_date);
    rsx! {
        Modal { title: title.to_string(), on_close: move |_| on_close.call(()),
            form {
                class: "tx-form",
                onsubmit: move |e| {
                    e.prevent_default();
                    submit();
                },
                label { class: "field",
                    span { class: "field-label", "Card name" }
                    input {
                        r#type: "text",
                        placeholder: "e.g. BPI Gold, Visa",
                        maxlength: "40",
                        value: "{name}",
                        onmounted: move |e| async move { let _ = e.set_focus(true).await; },
                        oninput: move |e| { name.set(e.value()); error.set(None); },
                    }
                }
                div { class: "field-row",
                    label { class: "field grow",
                        span { class: "field-label", "Credit limit" }
                        div { class: "amount-input",
                            span { class: "currency-symbol", "{cur.symbol}" }
                            input { r#type: "text", inputmode: "decimal", placeholder: "0", value: "{limit}",
                                oninput: move |e| { limit.set(e.value()); error.set(None); } }
                        }
                    }
                    label { class: "field grow",
                        span { class: "field-label", "Owed right now" }
                        div { class: "amount-input",
                            span { class: "currency-symbol", "{cur.symbol}" }
                            input { r#type: "text", inputmode: "decimal", placeholder: "0", value: "{owed}",
                                oninput: move |e| { owed.set(e.value()); error.set(None); } }
                        }
                    }
                }
                p { class: "field-hint",
                    "\"Owed right now\" is your balance on {opening_label}. Purchases you add after that are counted on top."
                }
                div { class: "field-row",
                    label { class: "field grow",
                        span { class: "field-label", "Billing date" }
                        select {
                            "aria-describedby": "card-dates-hint",
                            value: statement_day().map(|d| d.to_string()).unwrap_or_default(),
                            onchange: move |e| statement_day.set(e.value().parse().ok()),
                            option { value: "", selected: statement_day().is_none(), "Not sure (3 weeks before due)" }
                            for d in day_options() {
                                option { value: "{d}", selected: statement_day() == Some(d), "{ordinal(d)} of the month" }
                            }
                        }
                    }
                    label { class: "field grow",
                        span { class: "field-label", "Due date" }
                        select {
                            "aria-describedby": "card-dates-hint",
                            value: "{due_day}",
                            onchange: move |e| if let Ok(v) = e.value().parse() { due_day.set(v) },
                            for d in day_options() {
                                option { value: "{d}", selected: d == due_day(), "{ordinal(d)} of the month" }
                            }
                        }
                    }
                }
                p { class: "field-hint", id: "card-dates-hint",
                    "The billing date is your statement date: the day your purchases are totaled into a bill. The due date is the last day to pay that bill without interest."
                }
                if let Some((billed_on, due)) = ask_unpaid {
                    fieldset { class: "field",
                        legend { class: "field-label",
                            "Your {billed_on.format(\"%b %-d\")} bill is due {due.format(\"%b %-d\")}. How much of it is still unpaid?"
                        }
                        div { class: "chips",
                            for (choice, label) in [(Unpaid::None, "Already paid"), (Unpaid::All, "All I owe"), (Unpaid::Part, "Part of it")] {
                                button {
                                    r#type: "button",
                                    class: if unpaid() == Some(choice) { "chip on" } else { "chip" },
                                    "aria-pressed": "{unpaid() == Some(choice)}",
                                    onclick: move |_| { unpaid.set(Some(choice)); error.set(None); },
                                    "{label}"
                                }
                            }
                        }
                        if unpaid() == Some(Unpaid::Part) {
                            div { class: "amount-input",
                                span { class: "currency-symbol", "{cur.symbol}" }
                                input {
                                    r#type: "text",
                                    inputmode: "decimal",
                                    placeholder: "Unpaid on the {due.format(\"%b %-d\")} bill",
                                    "aria-label": "Still unpaid on the bill due {due.format(\"%b %-d\")}",
                                    value: "{unpaid_part}",
                                    oninput: move |e| { unpaid_part.set(e.value()); error.set(None); },
                                }
                            }
                        }
                        span { class: "field-hint block",
                            {
                                let next_due = YearMonth::of(due).next().day(due_day() as u32);
                                match unpaid() {
                                    Some(Unpaid::None) => format!("All {} you owe goes on your next bill, due {}.", cur.format(owed_now), next_due.format("%b %-d")),
                                    Some(Unpaid::All) => format!("All {} is due {}.", cur.format(owed_now), due.format("%b %-d")),
                                    Some(Unpaid::Part) => format!("That part is due {}. The rest goes on your next bill, due {}.", due.format("%b %-d"), next_due.format("%b %-d")),
                                    None => "Anything not on that bill goes on your next one.".to_string(),
                                }
                            }
                        }
                    }
                }
                label { class: "field",
                    span { class: "field-label", "Interest rate per year (optional)" }
                    input { r#type: "text", inputmode: "decimal", placeholder: "e.g. 36 (3% a month)", value: "{apr}",
                        oninput: move |e| { apr.set(e.value()); error.set(None); } }
                }
                if let Some(msg) = error() {
                    p { class: "form-error", role: "alert", Svg { icon: Icon::Alert, size: 16 } "{msg}" }
                }
                div { class: "dialog-actions",
                    button { r#type: "button", class: "btn ghost", onclick: move |_| on_close.call(()), "Cancel" }
                    button { r#type: "submit", class: "btn primary", if id.is_some() { "Save changes" } else { "Add card" } }
                }
            }
        }
    }
}

#[component]
fn SavingsDialog(id: Option<u64>, on_close: EventHandler<()>) -> Element {
    let store = use_store();
    let existing = id.and_then(|id| store.data.peek().savings_account(id).cloned());
    let mut name = use_signal(|| existing.as_ref().map(|a| a.name.clone()).unwrap_or_default());
    let mut opening = use_signal(|| {
        existing.as_ref().map(|a| cents_to_input(a.opening_balance)).unwrap_or_default()
    });
    let mut error = use_signal(|| None::<String>);
    let cur = PESO;

    let mut submit = move || {
        let amount = if opening().trim().is_empty() {
            0
        } else {
            match parse_amount(&opening()) {
                Ok(v) => v,
                Err(e) => return error.set(Some(e.to_string())),
            }
        };
        let mut result = Ok(());
        match id {
            Some(id) => store.update(|d| result = d.update_savings(id, &name(), amount)),
            None => store.update(|d| result = d.add_savings(&name(), amount).map(|_| ())),
        }
        match result {
            Ok(()) => {
                on_close.call(());
                store.notify(if id.is_some() { "Savings account updated." } else { "Savings account added." }, None);
            }
            Err(e) => error.set(Some(e.to_string())),
        }
    };

    rsx! {
        Modal {
            title: if id.is_some() { "Edit savings account".to_string() } else { "Add savings account".to_string() },
            on_close: move |_| on_close.call(()),
            form {
                class: "tx-form",
                onsubmit: move |e| {
                    e.prevent_default();
                    submit();
                },
                label { class: "field",
                    span { class: "field-label", "Account name" }
                    input {
                        r#type: "text",
                        placeholder: "e.g. Digital bank savings",
                        maxlength: "40",
                        value: "{name}",
                        onmounted: move |e| async move { let _ = e.set_focus(true).await; },
                        oninput: move |e| { name.set(e.value()); error.set(None); },
                    }
                }
                label { class: "field",
                    span { class: "field-label", "Balance before using Runway" }
                    div { class: "amount-input",
                        span { class: "currency-symbol", "{cur.symbol}" }
                        input { r#type: "text", inputmode: "decimal", placeholder: "0", value: "{opening}",
                            oninput: move |e| { opening.set(e.value()); error.set(None); } }
                    }
                    span { class: "field-hint", "Record later deposits and withdrawals with Put in and Take out." }
                }
                if let Some(msg) = error() {
                    p { class: "form-error", role: "alert", Svg { icon: Icon::Alert, size: 16 } "{msg}" }
                }
                div { class: "dialog-actions",
                    button { r#type: "button", class: "btn ghost", onclick: move |_| on_close.call(()), "Cancel" }
                    button { r#type: "submit", class: "btn primary", if id.is_some() { "Save changes" } else { "Add account" } }
                }
            }
        }
    }
}

#[component]
fn DebitTile(status: DebitStatus, on_edit: EventHandler<u64>, on_balance: EventHandler<u64>) -> Element {
    let store = use_store();
    let cur = PESO;
    let a = status;
    let id = a.account_id;
    let name = a.name.clone();
    let paydays = store.data.read().debit_account(id).map(|x| x.paydays.clone()).unwrap_or_default();
    let payday_text = match paydays.as_slice() {
        [] => None,
        [one] => Some(format!("{} of each month", ordinal(*one))),
        [first, second, ..] => Some(format!("{} and {} of each month", ordinal(*first), ordinal(*second))),
    };
    rsx! {
        article { class: "account-tile",
            header { class: "account-head",
                span { class: "account-icon debit", Svg { icon: Icon::Wallet, size: 18 } }
                h3 { "{a.name}" }
                button { class: "icon-btn", "aria-label": "Edit {a.name}", onclick: move |_| on_edit.call(id),
                    Svg { icon: Icon::Pencil, size: 16 }
                }
            }
            div { class: "account-balance",
                span { class: if a.balance < 0 { "big-figure negative" } else { "big-figure" },
                    if a.balance < 0 { "−{cur.format(-a.balance)}" } else { "{cur.format(a.balance)}" }
                }
                span { class: "muted", "available" }
            }
            dl { class: "account-facts",
                div {
                    dt { "Salary lands" }
                    dd {
                        if let Some(text) = payday_text {
                            "{text}"
                        } else {
                            span { class: "muted", "Not here" }
                        }
                    }
                }
                if let Some(next) = a.next_payday {
                    if a.payday_amount > 0 {
                        div {
                            dt { "Next payday" }
                            dd { "{next.format(\"%b %-d\")} " span { class: "muted", "(+{cur.format_whole(a.payday_amount)})" } }
                        }
                    }
                }
                div {
                    dt { "In this month" }
                    dd { "+{cur.format(a.month_in)}" }
                }
                div {
                    dt { "Out this month" }
                    dd { "−{cur.format(a.month_out)}" }
                }
            }
            if a.balance < 0 {
                p { class: "inline-alert warning",
                    Svg { icon: Icon::Alert, size: 16 }
                    "More went out than Runway knows came in. Update the balance to match your bank app."
                }
            }
            div { class: "button-row",
                button { class: "btn ghost small", onclick: move |_| on_balance.call(id), "Update balance" }
                button {
                    class: "btn ghost small danger-text push-left",
                    onclick: move |_| store.ask(
                        &format!("Remove {name}?"),
                        "Purchases and payments made with it stay in your records and count as cash.",
                        "Remove debit card",
                        ConfirmAction::DeleteDebit(id),
                    ),
                    "Remove"
                }
            }
        }
    }
}

#[component]
fn DebitDialog(id: Option<u64>, on_close: EventHandler<()>) -> Element {
    let store = use_store();
    let today = (store.today)();
    let existing = id.and_then(|id| store.data.peek().debit_account(id).cloned());
    let salary = store.data.peek().settings.salary;
    let salary_elsewhere = store.data.peek().payday_account().filter(|a| Some(a.id) != id).map(|a| a.name.clone());
    let mut name = use_signal(|| existing.as_ref().map(|a| a.name.clone()).unwrap_or_default());
    let mut balance = use_signal(String::new);
    let mut first = use_signal(|| existing.as_ref().and_then(|a| a.paydays.first().copied()));
    let mut second = use_signal(|| existing.as_ref().and_then(|a| a.paydays.get(1).copied()));
    let mut error = use_signal(|| None::<String>);
    let cur = PESO;
    let is_new = id.is_none();

    let mut submit = move || {
        let paydays: Vec<u8> = first().into_iter().chain(second().filter(|_| first().is_some())).collect();
        let input = DebitInput { name: name(), paydays };
        let mut result = Ok(());
        if let Some(id) = id {
            store.update(|d| result = d.update_debit(id, input));
        } else {
            let cents = if balance().trim().is_empty() {
                0
            } else {
                match parse_amount(&balance()) {
                    Ok(v) => v,
                    Err(e) => return error.set(Some(e.to_string())),
                }
            };
            store.update(|d| result = d.add_debit(input, cents, today).map(|_| ()));
        }
        match result {
            Ok(()) => {
                on_close.call(());
                store.notify(if is_new { "Debit card added." } else { "Debit card updated." }, None);
            }
            Err(e) => error.set(Some(e.to_string())),
        }
    };

    let per_payday = match (first(), second()) {
        (Some(_), Some(_)) => salary / 2,
        _ => salary,
    };
    rsx! {
        Modal {
            title: if is_new { "Add debit card".to_string() } else { "Edit debit card".to_string() },
            on_close: move |_| on_close.call(()),
            form {
                class: "tx-form",
                onsubmit: move |e| {
                    e.prevent_default();
                    submit();
                },
                label { class: "field",
                    span { class: "field-label", "Name" }
                    input {
                        r#type: "text",
                        placeholder: "e.g. BPI debit, GCash, Maya",
                        maxlength: "40",
                        value: "{name}",
                        onmounted: move |e| async move { let _ = e.set_focus(true).await; },
                        oninput: move |e| { name.set(e.value()); error.set(None); },
                    }
                }
                if is_new {
                    label { class: "field",
                        span { class: "field-label", "Balance right now" }
                        div { class: "amount-input",
                            span { class: "currency-symbol", "{cur.symbol}" }
                            input { r#type: "text", inputmode: "decimal", placeholder: "0.00", value: "{balance}",
                                oninput: move |e| { balance.set(e.value()); error.set(None); } }
                        }
                        span { class: "field-hint", "Copy it from your bank app. Runway keeps it up to date from what you record." }
                    }
                }
                div { class: "field-row",
                    label { class: "field grow",
                        span { class: "field-label", "Salary lands here on" }
                        select {
                            value: first().map(|d| d.to_string()).unwrap_or_default(),
                            onchange: move |e| first.set(e.value().parse().ok()),
                            option { value: "", selected: first().is_none(), "My salary doesn't go here" }
                            for d in 1..=31u8 {
                                option { value: "{d}", selected: first() == Some(d), "The {ordinal(d)}" }
                            }
                        }
                    }
                    if first().is_some() {
                        label { class: "field grow",
                            span { class: "field-label", "And also on" }
                            select {
                                value: second().map(|d| d.to_string()).unwrap_or_default(),
                                onchange: move |e| second.set(e.value().parse().ok()),
                                option { value: "", selected: second().is_none(), "Paid once a month" }
                                for d in 1..=31u8 {
                                    option { value: "{d}", selected: second() == Some(d), "The {ordinal(d)}" }
                                }
                            }
                        }
                    }
                }
                if first().is_some() {
                    span { class: "field-hint",
                        if salary > 0 {
                            "Runway adds {cur.format_whole(per_payday)} of your take-home pay here on each payday."
                        } else {
                            "Set your take-home pay in Settings so Runway can add it here on payday."
                        }
                        if let Some(other) = salary_elsewhere.clone() {
                            " It stops going to {other}."
                        }
                    }
                }
                if let Some(msg) = error() {
                    p { class: "form-error", role: "alert", Svg { icon: Icon::Alert, size: 16 } "{msg}" }
                }
                div { class: "dialog-actions",
                    button { r#type: "button", class: "btn ghost", onclick: move |_| on_close.call(()), "Cancel" }
                    button { r#type: "submit", class: "btn primary", if is_new { "Add debit card" } else { "Save changes" } }
                }
            }
        }
    }
}

#[component]
fn DebitBalanceDialog(id: u64, on_close: EventHandler<()>) -> Element {
    let store = use_store();
    let today = (store.today)();
    let current = {
        let data = store.data.peek();
        data.debit_account(id).map(|a| (a.name.clone(), finance_core::debit::debit_balance_on(&data, a, today)))
    };
    let Some((name, now)) = current else { return rsx! {} };
    let mut amount = use_signal(|| cents_to_input(now.max(0)));
    let mut error = use_signal(|| None::<String>);
    let cur = PESO;
    let mut submit = move || {
        let cents = match parse_amount(&amount()) {
            Ok(v) => v,
            Err(e) => return error.set(Some(e.to_string())),
        };
        store.update(|d| { let _ = d.set_debit_balance(id, cents, today); });
        on_close.call(());
        let diff = cents - now;
        let msg = if diff == 0 {
            "Balance confirmed.".to_string()
        } else {
            format!("Balance updated ({}{} from what Runway had).", if diff > 0 { "+" } else { "−" }, cur.format(diff.abs()))
        };
        store.notify(msg, None);
    };
    rsx! {
        Modal { title: format!("Update {name} balance"), on_close: move |_| on_close.call(()),
            form {
                class: "tx-form",
                onsubmit: move |e| {
                    e.prevent_default();
                    submit();
                },
                label { class: "field",
                    span { class: "field-label", "Balance in your bank app now" }
                    div { class: "amount-input",
                        span { class: "currency-symbol", "{cur.symbol}" }
                        input {
                            r#type: "text",
                            inputmode: "decimal",
                            value: "{amount}",
                            onmounted: move |e| async move { let _ = e.set_focus(true).await; },
                            oninput: move |e| { amount.set(e.value()); error.set(None); },
                        }
                    }
                    span { class: "field-hint",
                        "Runway thinks it's {cur.format(now)}. Everything you've recorded so far is treated as already included."
                    }
                }
                if let Some(msg) = error() {
                    p { class: "form-error", role: "alert", Svg { icon: Icon::Alert, size: 16 } "{msg}" }
                }
                div { class: "dialog-actions",
                    button { r#type: "button", class: "btn ghost", onclick: move |_| on_close.call(()), "Cancel" }
                    button { r#type: "submit", class: "btn primary", "Update balance" }
                }
            }
        }
    }
}

pub fn ordinal(n: u8) -> String {
    let suffix = match (n % 10, n % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

pub fn format_date(d: NaiveDate) -> String {
    d.format("%b %-d, %Y").to_string()
}
