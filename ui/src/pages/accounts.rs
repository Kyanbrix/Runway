//! Debit cards (money you have), credit cards (limits, statements, due dates)
//! and savings accounts.

use chrono::NaiveDate;
use dioxus::prelude::*;
use finance_core::wallet::{WALLET_COLORS, WalletEntry, WalletKind, account_transactions, wallet};
use finance_core::{
    AccountKind, AppData, DataError, PESO, Transaction,
    Bill, BillStatus, CardInput, CardStatus, DebitInput, DebitStatus, HEALTHY_UTILIZATION, SavingsStatus,
    TxKind, YearMonth, bill_waiting_on, card_bills, card_statuses, cents_to_input, debit_statuses, parse_amount, savings_statuses,
};

use crate::components::icons::{Icon, Svg};
use crate::components::installments::{InstallmentDialog, InstallmentList};
use crate::components::widgets::Modal;
use crate::pages::transactions::TxRow;
use crate::store::{ConfirmAction, Editor, use_store};

#[derive(Clone, Copy, PartialEq)]
enum Dialog {
    /// Which kind of account to add.
    Choose,
    Card(Option<u64>),
    Savings(Option<u64>),
    /// Add (`None`) or edit a bank debit card or an e-wallet.
    Debit(Option<u64>, AccountKind),
    DebitBalance(u64),
    /// Add (`id: None`) or edit an installment plan on a credit card.
    Installment { card: u64, id: Option<u64> },
}

/// What a wallet card shows, with the figures for its kind.
#[derive(Clone, PartialEq)]
enum Face {
    Debit(DebitStatus),
    Credit(CardStatus, Vec<Bill>),
    Savings(SavingsStatus),
}

#[derive(Clone, PartialEq)]
struct Slot {
    entry: WalletEntry,
    face: Face,
}

/// Names for the card colours, for screen readers (same order as `finish-N`).
const COLOR_NAMES: [&str; WALLET_COLORS as usize] =
    ["Green", "Indigo", "Plum", "Slate", "Ocean", "Terracotta", "Graphite", "Bronze"];

/// On phones one card fills the row, so the selected card follows the swipe:
/// after scrolling settles, report the card nearest the middle of the row.
const WALLET_SCROLL_JS: &str = r#"
if (window.__runwayWallet) document.removeEventListener('scroll', window.__runwayWallet, true);
let timer;
window.__runwayWallet = (e) => {
  const track = e.target;
  if (!(track instanceof Element) || !track.classList.contains('wallet-track')) return;
  if (window.innerWidth > 760) return;
  clearTimeout(timer);
  timer = setTimeout(() => {
    const box = track.getBoundingClientRect();
    const mid = box.left + box.width / 2;
    let best = null, dist = Infinity;
    for (const c of track.querySelectorAll('[data-wallet-id]')) {
      const r = c.getBoundingClientRect();
      const d = Math.abs(r.left + r.width / 2 - mid);
      if (d < dist) { dist = d; best = c; }
    }
    if (best) { try { dioxus.send(Number(best.dataset.walletId)); } catch (_) {} }
  }, 90);
};
document.addEventListener('scroll', window.__runwayWallet, true);
"#;

fn scroll_card_into_view(id: u64) {
    document::eval(&format!(
        "document.querySelector('[data-wallet-id=\"{id}\"]')?.scrollIntoView({{behavior: 'smooth', inline: 'center', block: 'nearest'}})"
    ));
}

fn signed(amount: i64) -> String {
    if amount < 0 { format!("−{}", PESO.format(-amount)) } else { PESO.format(amount) }
}

#[component]
pub fn Accounts() -> Element {
    let store = use_store();
    let mut dialog = use_signal(|| None::<Dialog>);
    let mut selected = use_signal(|| None::<u64>);
    let today = (store.today)();
    let month = (store.month)();
    let data = store.data.read();
    let cards = card_statuses(&data, today, YearMonth::of(today));
    let debits = debit_statuses(&data, today, month);
    let savings = savings_statuses(&data, month);
    let slots: Vec<Slot> = wallet(&data)
        .into_iter()
        .filter_map(|entry| {
            let face = match entry.kind {
                WalletKind::Debit => Face::Debit(debits.iter().find(|s| s.account_id == entry.id)?.clone()),
                WalletKind::Credit => {
                    let status = cards.iter().find(|s| s.card_id == entry.id)?.clone();
                    Face::Credit(status, card_bills(&data, data.card(entry.id)?, today))
                }
                WalletKind::Savings => Face::Savings(savings.iter().find(|s| s.account_id == entry.id)?.clone()),
            };
            Some(Slot { entry, face })
        })
        .collect();
    drop(data);
    let cur = PESO;
    let in_debit: i64 = debits.iter().map(|a| a.balance).sum();
    // Credit-card bills that are billed and waiting to be paid (or overdue).
    let to_pay: Vec<(u64, String, i64, NaiveDate)> = cards
        .iter()
        .filter_map(|c| {
            let overdue = c.overdue.map(|(_, u)| u).unwrap_or(0);
            let billed = if c.statement_open { 0 } else { c.amount_due };
            let amount = overdue + billed;
            (amount > 0).then(|| (c.card_id, c.name.clone(), amount, c.overdue.map(|(d, _)| d).unwrap_or(c.next_due)))
        })
        .collect();
    let bills_total: i64 = to_pay.iter().map(|b| b.2).sum();
    let mut editor = store.editor;

    let ids: Vec<u64> = slots.iter().map(|s| s.entry.id).collect();
    let current = selected().filter(|id| ids.contains(id)).or(ids.first().copied());
    let index = current.and_then(|id| ids.iter().position(|x| *x == id)).unwrap_or(0);
    let prev = index.checked_sub(1).and_then(|i| ids.get(i).copied());
    let next = ids.get(index + 1).copied();
    let current_slot = slots.get(index).cloned();

    let mut choose = move |id: u64| {
        selected.set(Some(id));
        scroll_card_into_view(id);
    };
    use_future(move || async move {
        let mut selected = selected;
        let mut events = document::eval(WALLET_SCROLL_JS);
        while let Ok(id) = events.recv::<u64>().await {
            selected.set(Some(id));
        }
    });

    rsx! {
        div { class: "page wallet-page",
            header { class: "page-head",
                h1 { class: "page-title", "Cards & savings" }
                if let Some(slot) = current_slot.clone() {
                    AccountMenu { key: "{slot.entry.id}", slot, on_dialog: move |d| dialog.set(Some(d)) }
                }
            }

            if slots.is_empty() {
                section { class: "panel wallet-empty",
                    Svg { icon: Icon::Wallet, size: 32 }
                    h2 { "Your wallet is empty" }
                    p { "Add your debit card or e-wallet first to see what you can spend, then your credit cards and savings. Swipe between them here." }
                    AddChoices { on_pick: move |d| dialog.set(Some(d)) }
                }
            } else {
                if !debits.is_empty() && bills_total > 0 {
                    div { class: if in_debit >= bills_total { "cover-note ok" } else { "cover-note short" },
                        Svg { icon: if in_debit >= bills_total { Icon::Check } else { Icon::Alert }, size: 18 }
                        div {
                            p { class: "cover-title",
                                if in_debit >= bills_total {
                                    "Your bank and e-wallet money can pay all {cur.format(bills_total)} of credit card bills"
                                } else {
                                    "Your bank and e-wallet money is {cur.format(bills_total - in_debit)} short of the credit card bills"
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

                div { class: "wallet",
                    button {
                        class: "icon-btn wallet-arrow",
                        "aria-label": "Previous card",
                        disabled: prev.is_none(),
                        onclick: move |_| if let Some(id) = prev { choose(id) },
                        Svg { icon: Icon::ChevronLeft, size: 20 }
                    }
                    div {
                        class: "wallet-track",
                        role: "group",
                        "aria-label": "Your cards and accounts. Use the left and right arrow keys to move between them.",
                        tabindex: "0",
                        onkeydown: move |e| {
                            let target = match e.key() {
                                Key::ArrowLeft => prev,
                                Key::ArrowRight => next,
                                _ => return,
                            };
                            e.prevent_default();
                            if let Some(id) = target {
                                choose(id);
                            }
                        },
                        for slot in slots.iter().cloned() {
                            WalletCard {
                                key: "{slot.entry.id}",
                                selected: Some(slot.entry.id) == current,
                                slot,
                                on_select: choose,
                            }
                        }
                        button { class: "wallet-card wallet-add", onclick: move |_| dialog.set(Some(Dialog::Choose)),
                            Svg { icon: Icon::Plus, size: 22 }
                            span { "Add a card or account" }
                        }
                    }
                    button {
                        class: "icon-btn wallet-arrow",
                        "aria-label": "Next card",
                        disabled: next.is_none(),
                        onclick: move |_| if let Some(id) = next { choose(id) },
                        Svg { icon: Icon::ChevronRight, size: 20 }
                    }
                }
                if ids.len() > 1 {
                    div { class: "wallet-dots",
                        for slot in slots.iter() {
                            button {
                                key: "{slot.entry.id}",
                                class: if Some(slot.entry.id) == current { "wallet-dot on" } else { "wallet-dot" },
                                "aria-label": "Show {slot.entry.name}",
                                "aria-current": if Some(slot.entry.id) == current { "true" } else { "false" },
                                onclick: {
                                    let id = slot.entry.id;
                                    move |_| choose(id)
                                },
                            }
                        }
                    }
                }

                if let Some(slot) = current_slot {
                    AccountDetails { key: "{slot.entry.id}", slot, today, on_dialog: move |d| dialog.set(Some(d)) }
                }
            }
        }

        match dialog() {
            Some(Dialog::Choose) => rsx! {
                Modal { title: "Add to your wallet".to_string(), on_close: move |_| dialog.set(None),
                    AddChoices { on_pick: move |d| dialog.set(Some(d)) }
                }
            },
            Some(Dialog::Card(id)) => rsx! { CardDialog { id, on_close: move |_| dialog.set(None) } },
            Some(Dialog::Savings(id)) => rsx! { SavingsDialog { id, on_close: move |_| dialog.set(None) } },
            Some(Dialog::Debit(id, kind)) => rsx! { DebitDialog { id, kind, on_close: move |_| dialog.set(None) } },
            Some(Dialog::DebitBalance(id)) => rsx! { DebitBalanceDialog { id, on_close: move |_| dialog.set(None) } },
            Some(Dialog::Installment { card, id }) => rsx! { InstallmentDialog { card, id, on_close: move |_| dialog.set(None) } },
            None => rsx! {},
        }
    }
}

/// The kinds of account, as big choices.
#[component]
fn AddChoices(on_pick: EventHandler<Dialog>) -> Element {
    rsx! {
        div { class: "add-choices",
            button { class: "add-choice", onclick: move |_| on_pick.call(Dialog::Debit(None, AccountKind::Bank)),
                span { class: "add-choice-icon finish-0", Svg { icon: Icon::Wallet, size: 18 } }
                span { strong { "Debit card" } span { "Money you have: where your salary lands and bills get paid from." } }
            }
            button { class: "add-choice", onclick: move |_| on_pick.call(Dialog::Debit(None, AccountKind::EWallet)),
                span { class: "add-choice-icon finish-2", Svg { icon: Icon::Phone, size: 18 } }
                span { strong { "E-wallet" } span { "GCash, Maya and other wallets." } }
            }
            button { class: "add-choice", onclick: move |_| on_pick.call(Dialog::Card(None)),
                span { class: "add-choice-icon finish-1", Svg { icon: Icon::Card, size: 18 } }
                span { strong { "Credit card" } span { "Limits, statements and due dates." } }
            }
            button { class: "add-choice", onclick: move |_| on_pick.call(Dialog::Savings(None)),
                span { class: "add-choice-icon finish-4", Svg { icon: Icon::PiggyBank, size: 18 } }
                span { strong { "Savings account" } span { "Money put aside, and the goals it fills." } }
            }
        }
    }
}

/// One card face in the wallet row.
#[component]
fn WalletCard(slot: Slot, selected: bool, on_select: EventHandler<u64>) -> Element {
    let cur = PESO;
    let e = slot.entry;
    let id = e.id;
    let class = if selected { format!("wallet-card finish-{} on", e.color) } else { format!("wallet-card finish-{}", e.color) };
    rsx! {
        button {
            class,
            "data-wallet-id": "{id}",
            "aria-pressed": "{selected}",
            onclick: move |_| on_select.call(id),
            match slot.face {
                Face::Debit(a) => rsx! {
                    span { class: "wc-top",
                        if a.kind == AccountKind::EWallet {
                            span { class: "wc-kind", Svg { icon: Icon::Phone, size: 16 } "E-wallet" }
                        } else {
                            span { class: "wc-kind", Svg { icon: Icon::Wallet, size: 16 } "Debit" }
                        }
                    }
                    span { class: "wc-name", "{e.name}" }
                    span { class: "wc-amount", "{signed(a.balance)}" }
                    span { class: "wc-caption", "available" }
                    span { class: "wc-foot",
                        if let Some(day) = a.next_payday.filter(|_| a.payday_amount > 0) {
                            "Payday {day.format(\"%b %-d\")}"
                        }
                    }
                },
                Face::Credit(c, _) => rsx! {
                    span { class: "wc-top",
                        span { class: "wc-kind", Svg { icon: Icon::Card, size: 16 } "Credit" }
                        if c.overdue.is_some() { span { class: "wc-badge", "Overdue" } }
                    }
                    span { class: "wc-name", "{e.name}" }
                    span { class: "wc-amount", "{cur.format(c.balance)}" }
                    span { class: "wc-caption", "owed of {cur.format_whole(c.limit)}" }
                    span { class: "wc-bar", span { class: "wc-bar-fill", style: "width: {(c.utilization * 100.0).clamp(0.0, 100.0)}%" } }
                    span { class: "wc-foot", "Due {c.next_due.format(\"%b %-d\")}" }
                },
                Face::Savings(s) => rsx! {
                    span { class: "wc-top", span { class: "wc-kind", Svg { icon: Icon::PiggyBank, size: 16 } "Savings" } }
                    span { class: "wc-name", "{e.name}" }
                    span { class: "wc-amount", "{cur.format(s.balance)}" }
                    span { class: "wc-caption", "saved" }
                    span { class: "wc-foot",
                        if s.deposited != s.withdrawn {
                            "{signed(s.deposited - s.withdrawn)} this month"
                        }
                    }
                },
            }
        }
    }
}

/// Everything about the selected card, under the wallet row.
fn kind_label(face: &Face) -> &'static str {
    match face {
        Face::Debit(a) if a.kind == AccountKind::EWallet => "E-wallet",
        Face::Debit(_) => "Debit card",
        Face::Credit(..) => "Credit card",
        Face::Savings(_) => "Savings account",
    }
}

/// The "⋯" menu in the page header: everything you can do with the selected
/// account (record a payment, move money, update the balance, edit, remove),
/// so the details below stay read-only. Adding lives on the last tile of the
/// card row. Keyed by account, so it closes when another card is selected.
#[component]
fn AccountMenu(slot: Slot, on_dialog: EventHandler<Dialog>) -> Element {
    let store = use_store();
    let mut editor = store.editor;
    let mut open = use_signal(|| false);
    let id = slot.entry.id;
    let name = slot.entry.name.clone();
    let kind = kind_label(&slot.face).to_lowercase();
    let transfer = move |kind: TxKind| Editor::Transfer { kind, account: Some(id), goal: None };
    // The actions that come first, before edit and remove.
    let actions: Vec<(Icon, &'static str, MenuAction)> = match &slot.face {
        Face::Debit(_) => vec![
            (Icon::Repeat, "Move money", MenuAction::Editor(transfer(TxKind::Move))),
            (Icon::Refresh, "Update balance", MenuAction::Dialog(Dialog::DebitBalance(id))),
        ],
        Face::Credit(..) => vec![
            (Icon::Check, "Record payment", MenuAction::Editor(transfer(TxKind::CardPayment))),
            (Icon::Plus, "Add installment", MenuAction::Dialog(Dialog::Installment { card: id, id: None })),
        ],
        Face::Savings(_) => vec![
            (Icon::Plus, "Put money in", MenuAction::Editor(transfer(TxKind::SavingsDeposit))),
            (Icon::Minus, "Take money out", MenuAction::Editor(transfer(TxKind::SavingsWithdrawal))),
        ],
    };
    let (edit, remove_body, remove_label, remove_action) = match &slot.face {
        Face::Debit(a) => (
            Dialog::Debit(Some(id), a.kind),
            "Purchases and payments made with it stay in your records and count as cash. Moves between it and cash are removed; their fees stay in your spending.",
            if a.kind == AccountKind::EWallet { "Remove e-wallet" } else { "Remove debit card" },
            ConfirmAction::DeleteDebit(id),
        ),
        Face::Credit(..) => (
            Dialog::Card(Some(id)),
            "Its payments are deleted. Purchases made with it stay in your spending, marked as cash.",
            "Remove card",
            ConfirmAction::DeleteCard(id),
        ),
        Face::Savings(_) => (
            Dialog::Savings(Some(id)),
            "Its deposits and withdrawals are deleted, and goals lose the money saved through it.",
            "Remove account",
            ConfirmAction::DeleteSavings(id),
        ),
    };
    rsx! {
        div { class: "menu-wrap",
            onkeydown: move |e: KeyboardEvent| if e.key() == Key::Escape { open.set(false) },
            button {
                class: "icon-btn menu-btn",
                "aria-label": "Options for {name}",
                "aria-haspopup": "menu",
                "aria-expanded": if open() { "true" } else { "false" },
                onclick: move |_| open.toggle(),
                Svg { icon: Icon::More, size: 20 }
            }
            if open() {
                div { class: "menu-backdrop", onclick: move |_| open.set(false) }
                div { class: "menu", role: "menu",
                    for (icon, label, action) in actions {
                        button { key: "{label}", class: "menu-item", role: "menuitem",
                            onclick: move |_| {
                                open.set(false);
                                match action {
                                    MenuAction::Dialog(d) => on_dialog.call(d),
                                    MenuAction::Editor(e) => editor.set(Some(e)),
                                }
                            },
                            Svg { icon, size: 16 } "{label}"
                        }
                    }
                    div { class: "menu-sep", role: "separator" }
                    button { class: "menu-item", role: "menuitem",
                        onclick: move |_| {
                            open.set(false);
                            on_dialog.call(edit);
                        },
                        Svg { icon: Icon::Pencil, size: 16 } "Edit {kind}"
                    }
                    button { class: "menu-item danger", role: "menuitem",
                        onclick: {
                            let title = format!("Remove {name}?");
                            move |_| {
                                open.set(false);
                                store.ask(&title, remove_body, remove_label, remove_action);
                            }
                        },
                        Svg { icon: Icon::Trash, size: 16 } "Remove {kind}"
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum MenuAction {
    Dialog(Dialog),
    Editor(Editor),
}

#[component]
fn AccountDetails(slot: Slot, today: NaiveDate, on_dialog: EventHandler<Dialog>) -> Element {
    let store = use_store();
    let cur = PESO;
    let id = slot.entry.id;
    let name = slot.entry.name.clone();
    let kind_label = kind_label(&slot.face);
    let month = (store.month)();
    // "this month", or "in November" when looking back at another month.
    let period = if month == YearMonth::of(today) {
        "this month".to_string()
    } else {
        format!("in {}", month.first_day().format("%B"))
    };
    let recent: Vec<Transaction> = {
        let data = store.data.read();
        account_transactions(&data, id).into_iter().take(10).cloned().collect()
    };

    rsx! {
        section { class: "panel wallet-details",
            header { class: "panel-head",
                div {
                    h2 { class: "panel-title", "{name}" }
                    p { class: "panel-sub", "{kind_label}" }
                }
            }
            match slot.face.clone() {
                Face::Credit(c, bills) => rsx! {
                    if let Some((date, unpaid)) = c.overdue {
                        p { class: "inline-alert critical", role: "alert",
                            Svg { icon: Icon::AlertOctagon, size: 16 }
                            "{cur.format(unpaid)} was due {date.format(\"%b %-d\")}. Pay it as soon as you can."
                        }
                    }
                    CreditFacts { status: c, bills, today }
                    InstallmentList { card: id, on_open: move |plan| on_dialog.call(Dialog::Installment { card: id, id: plan }) }
                },
                Face::Debit(a) => rsx! { DebitFacts { status: a, today, period: period.clone() } },
                Face::Savings(s) => rsx! { SavingsFacts { status: s, period: period.clone() } },
            }
        }

        section { class: "panel",
            header { class: "panel-head",
                h2 { class: "panel-title", "Recent activity" }
                if !recent.is_empty() {
                    button { class: "btn link", onclick: move |_| store.show_account(id), "See all" }
                }
            }
            if recent.is_empty() {
                p { class: "muted", "Nothing recorded with {name} yet." }
            } else {
                ul { class: "tx-list",
                    {recent.into_iter().map(|t| rsx! { TxRow { key: "{t.id}", tx: t, show_date: true } })}
                }
            }
        }

    }
}

#[component]
fn CreditFacts(status: CardStatus, bills: Vec<Bill>, today: NaiveDate) -> Element {
    let cur = PESO;
    let c = status;
    let pct = (c.utilization * 100.0).round();
    let state = if c.utilization >= 0.9 {
        "critical"
    } else if c.utilization > HEALTHY_UTILIZATION {
        "warning"
    } else {
        "ok"
    };
    let healthy_at = HEALTHY_UTILIZATION * 100.0;
    rsx! {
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
            if c.on_installment > 0 {
                div {
                    dt { "On installment, not billed yet" }
                    dd { "{cur.format_whole(c.on_installment)}" }
                }
            }
            if c.monthly_interest > 0 {
                div {
                    dt { "Interest if unpaid" }
                    dd { "≈ {cur.format_whole(c.monthly_interest)} a month" }
                }
            }
        }
    }
}

/// Money in and money out side by side, for the period being viewed.
#[component]
fn FlowTiles(in_label: &'static str, money_in: i64, out_label: &'static str, money_out: i64, period: String) -> Element {
    let cur = PESO;
    rsx! {
        div { class: "flow-tiles",
            div { class: "flow-tile",
                span { class: "flow-icon in", Svg { icon: Icon::ArrowDown, size: 16 } }
                span { class: "flow-label", "{in_label}" }
                span { class: "flow-amount", if money_in > 0 { "+" } "{cur.format(money_in)}" }
                span { class: "flow-period", "{period}" }
            }
            div { class: "flow-tile",
                span { class: "flow-icon out", Svg { icon: Icon::ArrowUp, size: 16 } }
                span { class: "flow-label", "{out_label}" }
                span { class: "flow-amount", if money_out > 0 { "−" } "{cur.format(money_out)}" }
                span { class: "flow-period", "{period}" }
            }
        }
    }
}

#[component]
fn DebitFacts(status: DebitStatus, today: NaiveDate, period: String) -> Element {
    let store = use_store();
    let cur = PESO;
    let a = status;
    let id = a.account_id;
    let (paydays, balance_date) = store
        .data
        .read()
        .debit_account(id)
        .map(|x| (x.paydays.clone(), Some(x.balance_date)))
        .unwrap_or_default();
    let payday_text = match paydays.as_slice() {
        [] => None,
        [one] => Some(format!("Every {}", ordinal(*one))),
        [first, second, ..] => Some(format!("Every {} and {}", ordinal(*first), ordinal(*second))),
    };
    let next_payday = a.next_payday.filter(|_| a.payday_amount > 0);
    rsx! {
        if a.balance < 0 {
            p { class: "inline-alert warning",
                Svg { icon: Icon::Alert, size: 16 }
                "More went out than Runway knows came in. Use ⋯ › Update balance to match your bank app."
            }
        }
        FlowTiles { in_label: "Money in", money_in: a.month_in, out_label: "Money out", money_out: a.month_out, period }
        div { class: "payday-row",
            span { class: "payday-icon", Svg { icon: Icon::Calendar, size: 18 } }
            if let Some(next) = next_payday {
                div { class: "payday-text",
                    span { class: "payday-label", "Next payday" }
                    span { class: "payday-title",
                        "{next.format(\"%b %-d\")}"
                        span { class: "muted", " · {relative_day((next - today).num_days())}" }
                    }
                    if let Some(text) = payday_text {
                        span { class: "payday-sub", "{text}" }
                    }
                }
                span { class: "payday-amount", "+{cur.format_whole(a.payday_amount)}" }
            } else if let Some(text) = payday_text {
                // Paydays are set but there's no salary amount in Settings.
                div { class: "payday-text",
                    span { class: "payday-label", "Salary lands" }
                    span { class: "payday-title", "{text}" }
                    span { class: "payday-sub", "Add your salary in Settings to see what arrives." }
                }
            } else {
                div { class: "payday-text",
                    span { class: "payday-label", "Payday" }
                    span { class: "payday-title", "No salary lands here" }
                    span { class: "payday-sub",
                        if a.kind == AccountKind::EWallet { "Set paydays from ⋯ › Edit e-wallet." } else { "Set paydays from ⋯ › Edit debit card." }
                    }
                }
            }
        }
        if let Some(date) = balance_date {
            p { class: "balance-note",
                "Balance last matched to your bank {bill_date(date, today)} ({relative_day((date - today).num_days())})."
            }
        }
    }
}

#[component]
fn SavingsFacts(status: SavingsStatus, period: String) -> Element {
    let a = status;
    rsx! {
        FlowTiles { in_label: "Put in", money_in: a.deposited, out_label: "Taken out", money_out: a.withdrawn, period }
    }
}

/// The card colour choice in the add and edit forms.
#[component]
fn ColorPicker(value: Signal<Option<u8>>) -> Element {
    let mut value = value;
    rsx! {
        div { class: "field",
            span { class: "field-label", id: "card-colour-label", "Card colour" }
            div { class: "color-picker", role: "radiogroup", "aria-labelledby": "card-colour-label",
                for c in 0..WALLET_COLORS {
                    button {
                        key: "{c}",
                        r#type: "button",
                        role: "radio",
                        "aria-checked": "{value() == Some(c)}",
                        "aria-label": "{COLOR_NAMES[c as usize]}",
                        class: "color-swatch finish-{c}",
                        onclick: move |_| value.set(Some(c)),
                    }
                }
            }
            if value().is_none() {
                span { class: "field-hint", "Picked for you if you leave it." }
            }
        }
    }
}

/// Applies the colour chosen in a form, if any.
fn apply_color(d: &mut AppData, id: u64, color: Option<u8>) -> Result<(), DataError> {
    match color {
        Some(c) => d.set_account_color(id, c),
        None => Ok(()),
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
    let color = use_signal(|| existing.as_ref().and_then(|c| c.color_slot));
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
            Some(id) => store.update(|d| result = d.update_card(id, input).and_then(|_| apply_color(d, id, color()))),
            None => store.update(|d| result = d.add_card(input).and_then(|new| apply_color(d, new, color()))),
        }
        match result {
            Ok(()) => {
                on_close.call(());
                store.notify(if id.is_some() { "Card updated." } else { "Card added." });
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
                ColorPicker { value: color }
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
    let color = use_signal(|| existing.as_ref().and_then(|a| a.color_slot));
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
            Some(id) => store.update(|d| result = d.update_savings(id, &name(), amount).and_then(|_| apply_color(d, id, color()))),
            None => store.update(|d| result = d.add_savings(&name(), amount).and_then(|new| apply_color(d, new, color()))),
        }
        match result {
            Ok(()) => {
                on_close.call(());
                store.notify(if id.is_some() { "Savings account updated." } else { "Savings account added." });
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
                ColorPicker { value: color }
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
fn DebitDialog(id: Option<u64>, kind: AccountKind, on_close: EventHandler<()>) -> Element {
    let store = use_store();
    let today = (store.today)();
    let existing = id.and_then(|id| store.data.peek().debit_account(id).cloned());
    let color = use_signal(|| existing.as_ref().and_then(|a| a.color_slot));
    let salary = store.data.peek().settings.salary;
    let salary_elsewhere = store.data.peek().payday_account().filter(|a| Some(a.id) != id).map(|a| a.name.clone());
    let mut name = use_signal(|| existing.as_ref().map(|a| a.name.clone()).unwrap_or_default());
    let mut balance = use_signal(String::new);
    let mut first = use_signal(|| existing.as_ref().and_then(|a| a.paydays.first().copied()));
    let mut second = use_signal(|| existing.as_ref().and_then(|a| a.paydays.get(1).copied()));
    let mut error = use_signal(|| None::<String>);
    let cur = PESO;
    let is_new = id.is_none();
    let wallet = kind == AccountKind::EWallet;
    let noun = if wallet { "e-wallet" } else { "debit card" };

    let mut submit = move || {
        let paydays: Vec<u8> = first().into_iter().chain(second().filter(|_| first().is_some())).collect();
        let input = DebitInput { name: name(), paydays, kind };
        let mut result = Ok(());
        if let Some(id) = id {
            store.update(|d| result = d.update_debit(id, input).and_then(|_| apply_color(d, id, color())));
        } else {
            let cents = if balance().trim().is_empty() {
                0
            } else {
                match parse_amount(&balance()) {
                    Ok(v) => v,
                    Err(e) => return error.set(Some(e.to_string())),
                }
            };
            store.update(|d| result = d.add_debit(input, cents, today).and_then(|new| apply_color(d, new, color())));
        }
        match result {
            Ok(()) => {
                on_close.call(());
                store.notify(match (is_new, wallet) {
                    (true, true) => "E-wallet added.",
                    (true, false) => "Debit card added.",
                    (false, true) => "E-wallet updated.",
                    (false, false) => "Debit card updated.",
                });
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
            title: if is_new { format!("Add {noun}") } else { format!("Edit {noun}") },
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
                        placeholder: if wallet { "e.g. GCash, Maya" } else { "e.g. BPI debit" },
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
                        span { class: "field-hint", if wallet { "Copy it from the app. Runway keeps it up to date from what you record." } else { "Copy it from your bank app. Runway keeps it up to date from what you record." } }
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
                ColorPicker { value: color }
                if let Some(msg) = error() {
                    p { class: "form-error", role: "alert", Svg { icon: Icon::Alert, size: 16 } "{msg}" }
                }
                div { class: "dialog-actions",
                    button { r#type: "button", class: "btn ghost", onclick: move |_| on_close.call(()), "Cancel" }
                    button { r#type: "submit", class: "btn primary", if is_new { "Add {noun}" } else { "Save changes" } }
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
        store.notify(msg);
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
