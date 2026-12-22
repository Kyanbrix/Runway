//! Debit cards (money you have), credit cards (limits, statements, due dates)
//! and loans, plus the account details, menu and forms the Savings page shares.

use chrono::NaiveDate;
use dioxus::prelude::*;
use finance_core::salary::DAY_BEFORE_MONTH_END;
use finance_core::wallet::{WALLET_COLORS, WalletEntry, WalletKind, account_transactions, inside_card, wallet};
use finance_core::{
    AccountKind, AppData, AtBank, CardDesign, DataError, card_design, PESO, Transaction,
    Bill, BillStatus, CardInput, CardStatus, DebitInput, DebitStatus, HEALTHY_UTILIZATION, SavingsStatus,
    DepositInput, LoanStatus, TxKind, YearMonth, bill_waiting_on, loan_statuses, card_bills, card_statuses, cents_to_input, debit_statuses, parse_amount, savings_statuses,
};

use crate::components::card_art::card_art;
use crate::components::icons::{Icon, Svg};
use crate::components::installments::{InstallmentDialog, InstallmentList};
use crate::components::loans::{LoanDialog, LoanFacts};
use crate::components::salary::day_range;
use crate::components::widgets::Modal;
use crate::pages::transactions::TxRow;
use crate::store::{ConfirmAction, Editor, Page, use_store};

#[derive(Clone, Copy, PartialEq)]
pub enum Dialog {
    /// Which kind of account to add.
    Choose,
    /// Add (`None`) or edit a credit card, or a buy now, pay later account (`true`).
    Card(Option<u64>, bool),
    Savings(Option<u64>),
    Loan(Option<u64>),
    /// A new security deposit; an existing one opens as `Savings`.
    NewDeposit,
    /// Add (`None`) or edit a bank debit card or an e-wallet.
    Debit(Option<u64>, AccountKind),
    DebitBalance(u64),
    /// Add (`id: None`) or edit an installment plan on a credit card.
    Installment { card: u64, id: Option<u64> },
}

/// What a wallet card shows, with the figures for its kind.
#[derive(Clone, PartialEq)]
pub enum Face {
    Debit(DebitStatus),
    Credit(CardStatus, Vec<Bill>),
    Savings(SavingsStatus),
    /// A security deposit the bank holds.
    Deposit(SavingsStatus),
    Loan(LoanStatus),
}

#[derive(Clone, PartialEq)]
pub struct Slot {
    pub entry: WalletEntry,
    pub face: Face,
    /// Savings and deposits at a debit card's bank, listed in its details.
    pub inside: Vec<Slot>,
}

/// Names for the card colours, for screen readers (same order as `finish-N`).
const COLOR_NAMES: [&str; WALLET_COLORS as usize] =
    ["Green", "Indigo", "Plum", "Slate", "Ocean", "Terracotta", "Graphite", "Bronze"];

/// The same slots as piggy bank colours (`pig-N`).
const PIG_NAMES: [&str; WALLET_COLORS as usize] =
    ["Mint", "Periwinkle", "Pink", "Slate", "Sky", "Peach", "Grey", "Honey"];

/// Cards lean towards the pointer or finger, and the light on them follows it.
const WALLET_TILT_JS: &str = r#"
if (!window.__runwayTilt) {
  window.__runwayTilt = true;
  const still = matchMedia('(prefers-reduced-motion: reduce)');
  let last = null;
  const rest = () => {
    if (last) for (const v of ['--rx', '--ry', '--mx', '--my']) last.style.removeProperty(v);
    last?.classList.remove('lit');
    last = null;
  };
  const lean = (e) => {
    const card = e.target instanceof Element ? e.target.closest('.wallet-card:not(.wallet-add)') : null;
    if (card !== last) rest();
    if (!card || still.matches) return;
    const r = card.getBoundingClientRect();
    const x = Math.min(1, Math.max(0, (e.clientX - r.left) / r.width));
    const y = Math.min(1, Math.max(0, (e.clientY - r.top) / r.height));
    card.style.setProperty('--ry', `${(x - 0.5) * 16}deg`);
    card.style.setProperty('--rx', `${(0.5 - y) * 12}deg`);
    card.style.setProperty('--mx', `${x * 100}%`);
    card.style.setProperty('--my', `${y * 100}%`);
    card.classList.add('lit');
    last = card;
  };
  document.addEventListener('pointermove', lean, { passive: true });
  document.addEventListener('pointerdown', lean, { passive: true });
  document.addEventListener('pointerup', (e) => { if (e.pointerType !== 'mouse') rest(); });
  document.addEventListener('pointercancel', rest);
  document.documentElement.addEventListener('pointerleave', rest);
}
"#;

/// The engraved rosette on a card, like the ones on banknotes: one line
/// weaving round a circle. Each account gets its own from its id.
fn rosette(seed: u64) -> String {
    const SHAPES: [(f64, f64); 6] = [(17.0, 6.0), (19.0, 7.0), (23.0, 8.0), (13.0, 5.0), (25.0, 7.0), (21.0, 8.0)];
    let (petals, turns) = SHAPES[(seed % 6) as usize];
    let depth = 0.30 + (seed / 6 % 4) as f64 * 0.04;
    let steps = (turns * 100.0) as usize;
    let mut path = String::with_capacity(steps * 14);
    for i in 0..steps {
        let t = i as f64 / steps as f64 * turns * std::f64::consts::TAU;
        let r = 72.0 * (1.0 + depth * (t * petals / turns).cos());
        path.push_str(&format!("{}{:.1} {:.1}", if i == 0 { 'M' } else { 'L' }, r * t.cos(), r * t.sin()));
    }
    path.push('Z');
    path
}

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
    let loans = loan_statuses(&data, today);
    let slot = |entry: WalletEntry| -> Option<Slot> {
        let face = match entry.kind {
            WalletKind::Debit => Face::Debit(debits.iter().find(|s| s.account_id == entry.id)?.clone()),
            WalletKind::Credit | WalletKind::PayLater => {
                let status = cards.iter().find(|s| s.card_id == entry.id)?.clone();
                Face::Credit(status, card_bills(&data, data.card(entry.id)?, today))
            }
            WalletKind::Savings => Face::Savings(savings.iter().find(|s| s.account_id == entry.id)?.clone()),
            WalletKind::Deposit => Face::Deposit(savings.iter().find(|s| s.account_id == entry.id)?.clone()),
            WalletKind::Loan => Face::Loan(loans.iter().find(|l| l.loan_id == entry.id)?.clone()),
        };
        Some(Slot { entry, face, inside: vec![] })
    };
    let slots: Vec<Slot> = wallet(&data)
        .into_iter()
        .filter_map(|entry| {
            let inside = inside_card(&data, entry.id).into_iter().filter_map(slot).collect();
            Some(Slot { inside, ..slot(entry)? })
        })
        .collect();
    drop(data);
    let cur = PESO;
    let in_debit: i64 = debits.iter().map(|a| a.balance).sum();
    // What's left after the bills would give a hidden balance away.
    let debit_hidden = debits.iter().any(|a| store.balance_hidden(a.account_id));
    let after_bills = |amount: String| if debit_hidden { HIDDEN.to_string() } else { amount };
    // Credit card and pay later bills that are billed and waiting to be paid (or overdue).
    let mut to_pay: Vec<(u64, String, i64, NaiveDate)> = cards
        .iter()
        .filter_map(|c| {
            let overdue = c.overdue.map(|(_, u)| u).unwrap_or(0);
            let billed = if c.statement_open { 0 } else { c.amount_due };
            let amount = overdue + billed;
            (amount > 0).then(|| (c.card_id, c.name.clone(), amount, c.overdue.map(|(d, _)| d).unwrap_or(c.next_due)))
        })
        .collect();
    // Loan payments missed or due within two weeks.
    to_pay.extend(loans.iter().filter_map(|l| {
        let next = l.next.filter(|(due, _)| (*due - today).num_days() <= 14);
        let amount = l.overdue.map_or(0, |(_, u)| u) + next.map_or(0, |(_, left)| left);
        Some((l.loan_id, l.name.clone(), amount, l.overdue.or(next)?.0))
    }));
    to_pay.sort_by_key(|b| b.3);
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
    use_effect(|| {
        document::eval(WALLET_TILT_JS);
    });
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
                h1 { class: "page-title", "Cards" }
                if let Some(slot) = current_slot.clone() {
                    AccountMenu { key: "{slot.entry.id}", slot, on_dialog: move |d| dialog.set(Some(d)) }
                }
            }

            if slots.is_empty() {
                section { class: "panel wallet-empty",
                    Svg { icon: Icon::Wallet, size: 32 }
                    h2 { "Your wallet is empty" }
                    p { "Add your debit card or e-wallet first to see what you can spend, then your credit cards, pay later and loans. Swipe between them here." }
                    AddChoices { on_pick: move |d| dialog.set(Some(d)) }
                }
            } else {
                if !debits.is_empty() && bills_total > 0 {
                    div { class: if in_debit >= bills_total { "cover-note ok" } else { "cover-note short" },
                        Svg { icon: if in_debit >= bills_total { Icon::Check } else { Icon::Alert }, size: 18 }
                        div {
                            p { class: "cover-title",
                                if in_debit >= bills_total {
                                    "Your bank and e-wallet money can pay all {cur.format(bills_total)} of bills"
                                } else {
                                    "Your bank and e-wallet money is {after_bills(cur.format(bills_total - in_debit))} short of your bills"
                                }
                            }
                            p { class: "cover-detail",
                                {to_pay.iter().map(|(_, name, amount, due)| format!("{name} {} by {}", cur.format(*amount), due.format("%b %-d"))).collect::<Vec<_>>().join(", ")}
                                if in_debit >= bills_total {
                                    ". You'd still have {after_bills(cur.format_whole(in_debit - bills_total))} after paying in full."
                                } else {
                                    ". Pay the earliest bill first and use your next payday for the rest."
                                }
                            }
                        }
                        if let Some((card, ..)) = to_pay.first().cloned() {
                            button {
                                class: "btn primary small",
                                onclick: move |_| editor.set(Some(Editor::Transfer {
                                    kind: if store.data.peek().loan(card).is_some() { TxKind::LoanPayment } else { TxKind::CardPayment },
                                    account: Some(card),
                                    goal: None,
                                })),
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
            Some(Dialog::Card(id, later)) => rsx! { CardDialog { id, later, on_close: move |_| dialog.set(None) } },
            Some(Dialog::NewDeposit) => rsx! { SavingsDialog { id: None, deposit: true, on_close: move |_| dialog.set(None) } },
            Some(Dialog::Loan(id)) => rsx! { LoanDialog { id, on_close: move |_| dialog.set(None) } },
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
            button { class: "add-choice", onclick: move |_| on_pick.call(Dialog::Card(None, false)),
                span { class: "add-choice-icon finish-1", Svg { icon: Icon::Card, size: 18 } }
                span { strong { "Credit card" } span { "Limits, statements and due dates." } }
            }
            button { class: "add-choice", onclick: move |_| on_pick.call(Dialog::Card(None, true)),
                span { class: "add-choice-icon finish-5", Svg { icon: Icon::Calendar, size: 18 } }
                span { strong { "Buy now, pay later" } span { "SPayLater, Atome, BillEase: buy today and pay the bill or installments later." } }
            }
            button { class: "add-choice", onclick: move |_| on_pick.call(Dialog::Loan(None)),
                span { class: "add-choice-icon finish-7", Svg { icon: Icon::ArrowDown, size: 18 } }
                span { strong { "Loan" } span { "Cash you borrowed from Maya, Atome or a bank, and pay back monthly." } }
            }
            button { class: "add-choice", onclick: move |_| on_pick.call(Dialog::Savings(None)),
                span { class: "add-choice-icon finish-4", Svg { icon: Icon::PiggyBank, size: 18 } }
                span { strong { "Savings account" } span { "Money put aside. It gets a piggy bank in Savings." } }
            }
            button { class: "add-choice", onclick: move |_| on_pick.call(Dialog::NewDeposit),
                span { class: "add-choice-icon finish-2", Svg { icon: Icon::Lock, size: 18 } }
                span { strong { "Security deposit" } span { "Money a bank holds so you can have a credit card, paid from your debit card there." } }
            }
        }
    }
}

/// One card face in the wallet row.
#[component]
fn WalletCard(slot: Slot, selected: bool, on_select: EventHandler<u64>) -> Element {
    let store = use_store();
    let cur = PESO;
    let e = slot.entry;
    let id = e.id;
    let hidden = store.balance_hidden(id);
    let inside = inside_total(&slot.inside, hidden);
    let rosette = use_hook(|| rosette(id));
    // Only bank cards are real cards with a chip.
    let chip = match &slot.face {
        Face::Debit(a) => a.kind == AccountKind::Bank,
        Face::Credit(c, _) => !c.pay_later,
        _ => false,
    };
    let art = e.design.map(card_art);
    let look = art.map(|(_, ink)| format!(" real {ink}")).unwrap_or_default();
    let class = format!("wallet-card finish-{}{look}{}", e.color, if selected { " on" } else { "" });
    rsx! {
        div {
            class,
            "data-wallet-id": "{id}",
            // Under the text, so the whole card picks it and the eye on top
            // is a button of its own.
            button {
                class: "wc-pick",
                "aria-label": "{e.name}",
                "aria-pressed": "{selected}",
                onclick: move |_| on_select.call(id),
            }
            if let Some((src, _)) = art {
                img { class: "wc-art", src, alt: "", draggable: "false" }
            } else {
                svg { class: "wc-rosette", view_box: "-100 -100 200 200", "aria-hidden": "true",
                    path { d: "{rosette}" }
                }
            }
            if chip && art.is_none() {
                svg { class: "wc-chip", view_box: "0 0 40 30", "aria-hidden": "true",
                    rect { x: "0.5", y: "0.5", width: "39", height: "29", rx: "6" }
                    path { d: "M0 10H13M0 20H13M27 10H40M27 20H40M13 0V30M27 0V30M13 15H27" }
                }
            }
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
                    CardBalance { id, name: e.name.clone(), amount: signed(a.balance) }
                    span { class: "wc-caption", "available" }
                    span { class: "wc-foot",
                        if let Some(text) = inside {
                            span { class: "wc-line", "{text}" }
                        }
                        if let Some(day) = a.next_payday.filter(|_| a.payday_amount > 0) {
                            span { class: "wc-line", "Payday {day_range(a.payday_from, day)}" }
                        }
                    }
                },
                Face::Credit(c, _) => rsx! {
                    span { class: "wc-top",
                        if c.pay_later {
                            span { class: "wc-kind", Svg { icon: Icon::Calendar, size: 16 } "Pay later" }
                        } else {
                            span { class: "wc-kind", Svg { icon: Icon::Card, size: 16 } "Credit" }
                        }
                        if c.overdue.is_some() { span { class: "wc-badge", "Overdue" } }
                    }
                    span { class: "wc-name", "{e.name}" }
                    CardBalance { id, name: e.name.clone(), amount: cur.format(c.balance) }
                    span { class: "wc-caption", "owed of {cur.format_whole(c.limit)}" }
                    span { class: if hidden { "wc-bar blank" } else { "wc-bar" }, span { class: "wc-bar-fill", style: "width: {(c.utilization * 100.0).clamp(0.0, 100.0)}%" } }
                    span { class: "wc-foot", "Due {c.next_due.format(\"%b %-d\")}" }
                },
                Face::Loan(l) => rsx! {
                    span { class: "wc-top",
                        span { class: "wc-kind", Svg { icon: Icon::ArrowDown, size: 16 } "Loan" }
                        if l.overdue.is_some() { span { class: "wc-badge", "Overdue" } }
                    }
                    span { class: "wc-name", "{e.name}" }
                    CardBalance { id, name: e.name.clone(), amount: cur.format(l.left) }
                    span { class: "wc-caption", if l.left > 0 { "left to pay of {cur.format_whole(l.total)}" } else { "paid off" } }
                    span { class: "wc-foot",
                        if let Some((due, left)) = l.next { "{cur.format_whole(left)} due {due.format(\"%b %-d\")}" }
                    }
                },
                Face::Deposit(s) => rsx! {
                    span { class: "wc-top", span { class: "wc-kind", Svg { icon: Icon::Lock, size: 16 } "Security deposit" } }
                    span { class: "wc-name", "{e.name}" }
                    CardBalance { id, name: e.name.clone(), amount: cur.format(s.balance) }
                    span { class: "wc-caption", "held by the bank" }
                    span { class: "wc-foot" }
                },
                // Savings are piggy banks on their own page.
                Face::Savings(_) => rsx! {},
            }
        }
    }
}

/// Shown instead of a hidden balance.
const HIDDEN: &str = "₱••••••";

/// The balance on a card, and the eye beside it that hides it.
#[component]
fn CardBalance(id: u64, name: String, amount: String) -> Element {
    let store = use_store();
    let hidden = store.balance_hidden(id);
    rsx! {
        span { class: "wc-money",
            if hidden {
                span { class: "wc-amount", "aria-label": "Balance hidden", role: "img", {HIDDEN} }
            } else {
                span { class: "wc-amount", "{amount}" }
            }
            button {
                class: "wc-eye",
                "aria-label": if hidden { "Show the balance of {name}" } else { "Hide the balance of {name}" },
                title: if hidden { "Show balance" } else { "Hide balance" },
                onclick: move |_| store.toggle_balance(id),
                Svg { icon: if hidden { Icon::EyeOff } else { Icon::Eye }, size: 18 }
            }
        }
    }
}

/// "+₱34,000 in savings and deposits": what else is at a debit card's bank.
fn inside_total(inside: &[Slot], hidden: bool) -> Option<String> {
    let sum = |held: bool| -> i64 {
        inside
            .iter()
            .map(|s| match &s.face {
                Face::Savings(a) if !held => a.balance,
                Face::Deposit(a) if held => a.balance,
                _ => 0,
            })
            .sum()
    };
    let (saved, held) = (sum(false), sum(true));
    let place = match (saved > 0, held > 0) {
        (true, true) => "savings and deposits",
        (true, false) => "savings",
        (false, true) => "a security deposit",
        (false, false) => return None,
    };
    let total = if hidden { HIDDEN.to_string() } else { PESO.format_whole(saved + held) };
    Some(format!("+{total} in {place}"))
}

/// "this month", or "in November" when looking back at another month.
fn period_name(month: YearMonth, today: NaiveDate) -> String {
    if month == YearMonth::of(today) { "this month".to_string() } else { format!("in {}", month.first_day().format("%B")) }
}

fn kind_label(face: &Face) -> &'static str {
    match face {
        Face::Debit(a) if a.kind == AccountKind::EWallet => "E-wallet",
        Face::Debit(_) => "Debit card",
        Face::Credit(c, _) if c.pay_later => "Buy now, pay later",
        Face::Credit(..) => "Credit card",
        Face::Savings(_) => "Savings account",
        Face::Deposit(_) => "Security deposit",
        Face::Loan(_) => "Loan",
    }
}

/// The "⋯" menu in the page header: everything you can do with the selected
/// account (record a payment, move money, update the balance, edit, remove),
/// so the details below stay read-only. Adding lives on the last tile of the
/// card row. Keyed by account, so it closes when another card is selected.
#[component]
pub fn AccountMenu(slot: Slot, on_dialog: EventHandler<Dialog>) -> Element {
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
            (Icon::Card, "ATM withdrawal", MenuAction::Editor(Editor::Atm(id))),
            (Icon::Refresh, "Update balance", MenuAction::Dialog(Dialog::DebitBalance(id))),
        ],
        Face::Credit(..) => vec![
            (Icon::Check, "Record payment", MenuAction::Editor(transfer(TxKind::CardPayment))),
            (Icon::Plus, "Add installment", MenuAction::Dialog(Dialog::Installment { card: id, id: None })),
        ],
        Face::Savings(_) => vec![
            (Icon::Plus, "Put money in", MenuAction::Editor(transfer(TxKind::SavingsDeposit))),
            (Icon::Minus, "Take money out", MenuAction::Editor(transfer(TxKind::SavingsWithdrawal))),
            (Icon::Refresh, "Update balance", MenuAction::Dialog(Dialog::DebitBalance(id))),
        ],
        Face::Loan(_) => vec![(Icon::Check, "Record payment", MenuAction::Editor(transfer(TxKind::LoanPayment)))],
        Face::Deposit(_) => vec![
            (Icon::Check, "Deposit returned", MenuAction::Editor(transfer(TxKind::SavingsWithdrawal))),
            (Icon::Plus, "Add to deposit", MenuAction::Editor(transfer(TxKind::SavingsDeposit))),
            (Icon::Refresh, "Update balance", MenuAction::Dialog(Dialog::DebitBalance(id))),
        ],
    };
    let (edit, remove_body, remove_label, remove_action) = match &slot.face {
        Face::Debit(a) if !slot.inside.is_empty() => (
            Dialog::Debit(Some(id), a.kind),
            "Purchases and payments made with it stay in your records and count as cash. Moves between it and cash are removed; their fees stay in your spending. The savings and deposits inside it stay in Runway.",
            if a.kind == AccountKind::EWallet { "Remove e-wallet" } else { "Remove debit card" },
            ConfirmAction::DeleteDebit(id),
        ),
        Face::Debit(a) => (
            Dialog::Debit(Some(id), a.kind),
            "Purchases and payments made with it stay in your records and count as cash. Moves between it and cash are removed; their fees stay in your spending.",
            if a.kind == AccountKind::EWallet { "Remove e-wallet" } else { "Remove debit card" },
            ConfirmAction::DeleteDebit(id),
        ),
        Face::Credit(c, _) if c.pay_later => (
            Dialog::Card(Some(id), true),
            "Its payments are deleted. Purchases made with it stay in your spending, marked as cash.",
            "Remove pay later",
            ConfirmAction::DeleteCard(id),
        ),
        Face::Credit(..) => (
            Dialog::Card(Some(id), false),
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
        Face::Loan(_) => (
            Dialog::Loan(Some(id)),
            "The money you recorded getting from it and paying to it is deleted too, so your account balances may change. A paid-off loan can stay here.",
            "Remove loan",
            ConfirmAction::DeleteLoan(id),
        ),
        Face::Deposit(_) => (
            Dialog::Savings(Some(id)),
            "Runway's record of this deposit is deleted, with any money you recorded going in or coming back.",
            "Remove deposit",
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
pub fn AccountDetails(slot: Slot, today: NaiveDate, on_dialog: EventHandler<Dialog>) -> Element {
    let store = use_store();
    let cur = PESO;
    let id = slot.entry.id;
    let name = slot.entry.name.clone();
    let mut editor = store.editor;
    let hidden = store.balance_hidden(id);
    let kind_label = match &slot.face {
        Face::Savings(_) => {
            let data = store.data.read();
            let card = data.bank_card(id).and_then(|c| data.debit_account(c)).map(|c| c.name.clone());
            card.map_or("Savings account".to_string(), |c| format!("Savings account, also shown inside {c}"))
        }
        face => kind_label(face).to_string(),
    };
    let month = (store.month)();
    let period = period_name(month, today);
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
                    CreditFacts { status: c, bills, today, hidden }
                    InstallmentList { card: id, on_open: move |plan| on_dialog.call(Dialog::Installment { card: id, id: plan }) }
                },
                Face::Debit(a) => rsx! { DebitFacts { status: a, today, period: period.clone() } },
                Face::Savings(s) => rsx! {
                    div { class: "pig-actions",
                        button { class: "btn primary",
                            onclick: move |_| editor.set(Some(Editor::Transfer { kind: TxKind::SavingsDeposit, account: Some(id), goal: None })),
                            Svg { icon: Icon::Plus, size: 18 } "Put money in"
                        }
                        button { class: "btn ghost",
                            onclick: move |_| editor.set(Some(Editor::Transfer { kind: TxKind::SavingsWithdrawal, account: Some(id), goal: None })),
                            Svg { icon: Icon::Minus, size: 18 } "Take money out"
                        }
                    }
                    SavingsFacts { status: s, period: period.clone() }
                },
                Face::Loan(l) => rsx! { LoanFacts { status: l } },
                Face::Deposit(_) => rsx! { DepositNote {} },
            }
            if !slot.inside.is_empty() {
                div { class: "inside",
                    h3 { class: "inside-title",
                        if matches!(&slot.face, Face::Debit(a) if a.kind == AccountKind::EWallet) { "Also in this e-wallet" } else { "Also at this bank" }
                    }
                    p { class: "panel-sub", "Not part of what's available on {name}." }
                    ul { class: "inside-list",
                        {slot.inside.iter().cloned().map(|s| rsx! { InsideAccount { key: "{s.entry.id}", slot: s, hidden, today, on_dialog } })}
                    }
                }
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
fn DepositNote() -> Element {
    rsx! {
        p { class: "balance-note", "The bank holds this to secure your credit card. It's still your money, but you can't use it, so Runway doesn't count it as savings." }
    }
}

/// A savings account or security deposit inside its bank's debit card: its
/// balance and "⋯" menu, opening to the month's moves and latest activity.
#[component]
fn InsideAccount(
    slot: Slot,
    /// The balance of the debit card it's in is hidden, so its own is too.
    hidden: bool,
    today: NaiveDate,
    on_dialog: EventHandler<Dialog>,
) -> Element {
    let store = use_store();
    let mut open = use_signal(|| false);
    let id = slot.entry.id;
    let name = slot.entry.name.clone();
    let (icon, what, balance) = match &slot.face {
        Face::Deposit(s) => (Icon::Lock, "Security deposit, held by the bank", s.balance),
        Face::Savings(s) => (Icon::PiggyBank, "Savings", s.balance),
        _ => return rsx! {},
    };
    let recent: Vec<Transaction> = if open() {
        account_transactions(&store.data.read(), id).into_iter().take(5).cloned().collect()
    } else {
        vec![]
    };
    rsx! {
        li { class: "inside-item",
            div { class: "inside-row",
                button {
                    class: "inside-main",
                    "aria-expanded": "{open}",
                    onclick: move |_| open.toggle(),
                    span { class: "inside-icon finish-{slot.entry.color}", Svg { icon, size: 18 } }
                    span { class: "inside-text",
                        span { class: "inside-name", "{name}" }
                        span { class: "inside-what", "{what}" }
                    }
                    span { class: "inside-amount", if hidden { {HIDDEN} } else { "{PESO.format(balance)}" } }
                    span { class: if open() { "inside-chevron open" } else { "inside-chevron" }, Svg { icon: Icon::ChevronRight, size: 16 } }
                }
                AccountMenu { slot: slot.clone(), on_dialog }
            }
            if open() {
                div { class: "inside-body",
                    match slot.face.clone() {
                        Face::Savings(s) => rsx! { SavingsFacts { status: s, period: period_name((store.month)(), today) } },
                        _ => rsx! { DepositNote {} },
                    }
                    if recent.is_empty() {
                        p { class: "muted", "Nothing recorded with {name} yet." }
                    } else {
                        div {
                            div { class: "inside-activity",
                                h4 { "Recent activity" }
                                button { class: "btn link", onclick: move |_| store.show_account(id), "See all" }
                            }
                            ul { class: "tx-list",
                                {recent.into_iter().map(|t| rsx! { TxRow { key: "{t.id}", tx: t, show_date: true } })}
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn CreditFacts(status: CardStatus, bills: Vec<Bill>, today: NaiveDate, hidden: bool) -> Element {
    let cur = PESO;
    let c = status;
    let pct = (c.utilization * 100.0).round();
    let state = if c.utilization >= 0.9 {
        "critical"
    } else if c.utilization > HEALTHY_UTILIZATION && !c.pay_later {
        "warning"
    } else {
        "ok"
    };
    let healthy_at = HEALTHY_UTILIZATION * 100.0;
    rsx! {
        // Both would give away what's owed.
        if !hidden {
            div { class: "util",
                div { class: "meter {state}",
                    div { class: "meter-fill", style: "width: {(c.utilization * 100.0).clamp(0.0, 100.0)}%" }
                    if !c.pay_later {
                        span { class: "util-mark", style: "left: {healthy_at}%", title: "30% of the limit" }
                    }
                }
                div { class: "util-foot",
                    span { "{pct:.0}% used" }
                    span { "{cur.format_whole(c.available)} available" }
                }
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
        [one] => Some(format!("Usually {}", payday_name(*one))),
        [first, second, ..] => Some(format!("Usually {} and {}", payday_name(*first), payday_name(*second))),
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
                        "{day_range(a.payday_from, next)}"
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
                "Balance last set {bill_date(date, today)} ({relative_day((date - today).num_days())})."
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
pub fn ColorPicker(
    value: Signal<Option<u8>>,
    #[props(default)] piggy: bool,
    /// The bank's real card, offered first.
    #[props(default)]
    design: Option<CardDesign>,
    /// Set when a colour is picked over the bank's card.
    #[props(default)]
    plain: Option<Signal<bool>>,
) -> Element {
    let mut value = value;
    let real = design.is_some() && plain.is_some_and(|p| !p());
    let art = design.map(|d| card_art(d).0);
    let (names, finish) = if piggy { (PIG_NAMES, "pig-swatch pig") } else { (COLOR_NAMES, "finish") };
    rsx! {
        div { class: "field",
            span { class: "field-label", id: "card-colour-label", if piggy { "Piggy bank colour" } else if art.is_some() { "Card design" } else { "Card colour" } }
            div { class: "color-picker", role: "radiogroup", "aria-labelledby": "card-colour-label",
                if let (Some(src), Some(mut plain)) = (art, plain) {
                    button {
                        r#type: "button",
                        role: "radio",
                        "aria-checked": "{real}",
                        "aria-label": "The bank's real card",
                        class: "color-swatch real",
                        onclick: move |_| plain.set(false),
                        img { src, alt: "" }
                    }
                }
                for c in 0..WALLET_COLORS {
                    button {
                        key: "{c}",
                        r#type: "button",
                        role: "radio",
                        "aria-checked": "{!real && value() == Some(c)}",
                        "aria-label": "{names[c as usize]}",
                        class: "color-swatch {finish}-{c}",
                        onclick: move |_| {
                            value.set(Some(c));
                            if let Some(mut plain) = plain {
                                plain.set(true);
                            }
                        },
                    }
                }
            }
            if real {
                span { class: "field-hint", "Looks like the bank's real card. Pick a colour for a plain one." }
            } else if value().is_none() {
                span { class: "field-hint", "Picked for you if you leave it." }
            }
        }
    }
}

/// Applies the colour chosen in a form, if any.
pub fn apply_color(d: &mut AppData, id: u64, color: Option<u8>) -> Result<(), DataError> {
    match color {
        Some(c) => d.set_account_color(id, c),
        None => Ok(()),
    }
}

/// `apply_color` for a debit or credit card, which can also look like the
/// bank's real one.
fn apply_look(d: &mut AppData, id: u64, color: Option<u8>, plain: bool) -> Result<(), DataError> {
    apply_color(d, id, color)?;
    d.set_plain_card(id, plain)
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
fn bill_sentence(b: &Bill, today: NaiveDate, fixed: bool) -> String {
    let cur = PESO;
    let start = bill_date(b.period_start, today);
    let billed_on = bill_date(b.billing_date, today);
    let due = bill_date(b.due, today);
    let mut text = if b.opening_balance {
        format!("This bill is the {} that was billed and still unpaid when you added this account.", cur.format(b.billed))
    } else if fixed {
        format!("This bill's date is {billed_on}. It uses the amount you set as owed, not the purchases you add.")
    } else if b.status == BillStatus::Open {
        format!(
            "Purchases from {start} to {billed_on} go on this bill. It's {} so far and will be due {due}.",
            cur.format(b.billed)
        )
    } else {
        format!("Purchases from {start} to {billed_on} were billed on {billed_on}.")
    };
    if b.from_before > 0 {
        text.push_str(&format!(" It includes the {} you owed when you last set it.", cur.format(b.from_before)));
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
    let fixed = use_store().data.read().balances_fixed();
    let sentence = bill_sentence(&b, today, fixed);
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
                if !b.opening_balance && !fixed {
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
fn CardDialog(id: Option<u64>, later: bool, on_close: EventHandler<()>) -> Element {
    let store = use_store();
    let today = (store.today)();
    let existing = id.and_then(|id| store.data.peek().card(id).cloned());
    let color = use_signal(|| existing.as_ref().and_then(|c| c.color_slot));
    let plain = use_signal(|| existing.as_ref().is_some_and(|c| c.plain_card));
    let mut pay_later = use_signal(|| later);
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
    let fixed = store.data.peek().balances_fixed();
    let shown_owed = existing
        .as_ref()
        .map(|c| finance_core::accounts::balance_on(&store.data.peek(), c, today).max(0));
    let mut owed = use_signal(|| {
        existing.as_ref().map(|c| cents_to_input(shown_owed.unwrap_or(c.opening_balance))).unwrap_or_default()
    });
    // A new figure is what's owed as of today. Left alone, everything about it
    // stays as it was.
    let retyped = existing.is_some() && parse_amount(&owed()).unwrap_or(0) != shown_owed.unwrap_or(0);
    let kept_opening = existing.as_ref().filter(|_| !retyped).map(|c| c.opening_balance);
    let opening_date = existing.as_ref().filter(|_| !retyped).map(|c| c.opening_date).unwrap_or(today);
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
    let title = match (id.is_some(), pay_later()) {
        (true, true) => "Edit pay later",
        (true, false) => "Edit credit card",
        (false, true) => "Add buy now, pay later",
        (false, false) => "Add credit card",
    };
    let waiting = bill_waiting_on(due_day(), statement_day(), opening_date);
    let owed_now = kept_opening.unwrap_or_else(|| parse_amount(&owed()).unwrap_or(0));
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
        let owed_c = kept_opening.unwrap_or(owed_c);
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
            Some(id) => store.update(|d| result = d.update_card(id, input).and_then(|_| d.set_pay_later(id, pay_later())).and_then(|_| apply_look(d, id, color(), plain()))),
            None => store.update(|d| result = d.add_card(input).and_then(|new| d.set_pay_later(new, pay_later()).and_then(|_| apply_look(d, new, color(), plain())))),
        }
        match result {
            Ok(()) => {
                on_close.call(());
                store.notify(match (id.is_some(), pay_later()) {
                    (true, true) => "Pay later updated.",
                    (true, false) => "Card updated.",
                    (false, true) => "Pay later added.",
                    (false, false) => "Card added.",
                });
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
                div { class: "segmented", role: "radiogroup", "aria-label": "Kind",
                    for (value, label, icon) in [(false, "Credit card", Icon::Card), (true, "Pay later", Icon::Calendar)] {
                        button {
                            key: "{label}",
                            r#type: "button",
                            role: "radio",
                            "aria-checked": "{pay_later() == value}",
                            class: if pay_later() == value { "seg-opt on" } else { "seg-opt" },
                            onclick: move |_| pay_later.set(value),
                            Svg { icon, size: 16 }
                            "{label}"
                        }
                    }
                }
                label { class: "field",
                    span { class: "field-label", if pay_later() { "Name" } else { "Card name" } }
                    input {
                        r#type: "text",
                        placeholder: if pay_later() { "e.g. SPayLater, Atome" } else { "e.g. BPI Gold, Visa" },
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
                    if fixed {
                        "This stays as you set it: purchases you add don't change it. A payment you record lowers it."
                    } else {
                        "New purchases are added to this. Transactions dated before {opening_label} don't change it."
                    }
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
                    span { class: "field-label", if pay_later() { "Interest on late bills, per year (optional)" } else { "Interest rate per year (optional)" } }
                    input { r#type: "text", inputmode: "decimal", placeholder: "e.g. 36 (3% a month)", value: "{apr}",
                        oninput: move |e| { apr.set(e.value()); error.set(None); } }
                    if pay_later() {
                        span { class: "field-hint", "Paying something in installments? Save this first, then add each plan with ⋯ › Add installment." }
                    }
                }
                ColorPicker { value: color, plain, design: card_design(&name(), if pay_later() { WalletKind::PayLater } else { WalletKind::Credit }) }
                if let Some(msg) = error() {
                    p { class: "form-error", role: "alert", Svg { icon: Icon::Alert, size: 16 } "{msg}" }
                }
                div { class: "dialog-actions",
                    button { r#type: "button", class: "btn ghost", onclick: move |_| on_close.call(()), "Cancel" }
                    button { r#type: "submit", class: "btn primary", if id.is_some() { "Save changes" } else if pay_later() { "Add pay later" } else { "Add card" } }
                }
            }
        }
    }
}

#[component]
pub fn SavingsDialog(id: Option<u64>, #[props(default)] deposit: bool, on_close: EventHandler<()>) -> Element {
    let store = use_store();
    let existing = id.and_then(|id| store.data.peek().savings_account(id).cloned());
    let color = use_signal(|| existing.as_ref().and_then(|a| a.color_slot));
    let mut held = use_signal(|| existing.as_ref().map_or(deposit, |a| a.security_deposit));
    let mut name = use_signal(|| existing.as_ref().map(|a| a.name.clone()).unwrap_or_default());
    let mut opening = use_signal(|| {
        let data = store.data.peek();
        let now = savings_statuses(&data, YearMonth::of((store.today)())).into_iter().find(|s| Some(s.account_id) == id);
        now.filter(|s| s.balance > 0).map(|s| cents_to_input(s.balance)).unwrap_or_default()
    });
    // Once there's an account, its balance is changed with Update balance. A
    // deposit with nothing recorded can still say how it was paid.
    let has_history = id.is_some_and(|id| {
        store.data.peek().transactions.iter().any(|t| t.kind.is_savings() && t.account == Some(id))
    });
    let fixed = store.data.peek().balances_fixed();
    let asks_amount = move || id.is_none() || (held() && !has_history);
    let mut error = use_signal(|| None::<String>);
    let cur = PESO;
    let today = (store.today)();
    // The debit card at the same bank: the one picked, else the one whose name
    // has the same bank. Only savings can have none.
    let mut picked = use_signal(|| existing.as_ref().map_or(AtBank::ByName, |a| a.at_bank()));
    let bank_card = move || match picked() {
        AtBank::Card(id) => Some(id),
        AtBank::OwnCard if !held() => None,
        _ => store.data.read().debit_named_like(&name()),
    };
    let mut from_card = use_signal(|| false);
    let mut paid_on = use_signal(|| today.to_string());
    let cards: Vec<(u64, String, NaiveDate)> =
        store.data.read().debit_accounts.iter().map(|a| (a.id, a.name.clone(), a.balance_date)).collect();
    let card = cards.iter().find(|c| Some(c.0) == bank_card()).cloned();
    let inside = card.as_ref().map(|c| c.1.clone());
    let own_card = card.is_none();
    let has_amount = asks_amount() && parse_amount(&opening()).is_ok_and(|c| c > 0);
    let paid_day = NaiveDate::parse_from_str(&paid_on(), "%Y-%m-%d").ok().filter(|d| *d <= today);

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
        if held() {
            let paid = asks_amount() && from_card() && amount > 0 && bank_card().is_some();
            if paid && paid_day.is_none() {
                return error.set(Some("Pick the day you paid it, up to today.".into()));
            }
            let input = DepositInput {
                name: name(),
                amount: asks_amount().then_some(amount),
                debit: bank_card(),
                paid_on: paid_day.filter(|_| paid),
            };
            store.update(|d| result = d.save_deposit(id, input, today).and_then(|id| apply_color(d, id, color())));
        } else {
            let amount = id.is_none().then_some(amount);
            store.update(|d| result = d.save_savings(id, &name(), amount, picked(), today).and_then(|id| apply_color(d, id, color())));
        }
        match result {
            Ok(()) => {
                on_close.call(());
                let what = if held() { "Security deposit" } else { "Savings account" };
                let done = if id.is_some() { "updated" } else { "added" };
                // It may have no card in the row, so say where it went.
                match &inside {
                    Some(card) if held() => store.notify(format!("{what} {done}. It's inside {card}.")),
                    _ => store.notify(format!("{what} {done}.")),
                }
                // Added from Cards: show the new piggy bank.
                if !held() && id.is_none() {
                    store.go(Page::Savings);
                }
            }
            Err(e) => error.set(Some(e.to_string())),
        }
    };

    rsx! {
        Modal {
            title: format!("{} {}", if id.is_some() { "Edit" } else { "Add" }, if held() { "security deposit" } else { "savings account" }),
            on_close: move |_| on_close.call(()),
            form {
                class: "tx-form",
                onsubmit: move |e| {
                    e.prevent_default();
                    submit();
                },
                div { class: "field",
                    div { class: "segmented", role: "radiogroup", "aria-label": "Kind",
                        for (value, label, icon) in [(false, "Savings", Icon::PiggyBank), (true, "Security deposit", Icon::Lock)] {
                            button {
                                key: "{label}",
                                r#type: "button",
                                role: "radio",
                                "aria-checked": "{held() == value}",
                                class: if held() == value { "seg-opt on" } else { "seg-opt" },
                                onclick: move |_| held.set(value),
                                Svg { icon, size: 16 }
                                "{label}"
                            }
                        }
                    }
                    if held() {
                        span { class: "field-hint", "Money a bank holds so you can have a credit card. It's yours, but it doesn't count as savings." }
                    }
                }
                label { class: "field",
                    span { class: "field-label", if held() { "Name" } else { "Account name" } }
                    input {
                        r#type: "text",
                        placeholder: if held() { "e.g. UnionBank deposit" } else { "e.g. Digital bank savings" },
                        maxlength: "40",
                        value: "{name}",
                        onmounted: move |e| async move { let _ = e.set_focus(true).await; },
                        oninput: move |e| { name.set(e.value()); error.set(None); },
                    }
                }
                if !cards.is_empty() {
                    fieldset { class: "field",
                        legend { class: "field-label", "Debit card at the same bank" }
                        div { class: "chips",
                            {cards.iter().map(|(id, name, _)| {
                                let id = *id;
                                let on = bank_card() == Some(id);
                                rsx! {
                                    button {
                                        key: "b{id}",
                                        r#type: "button",
                                        class: if on { "chip on" } else { "chip" },
                                        "aria-pressed": "{on}",
                                        onclick: move |_| { picked.set(AtBank::Card(id)); error.set(None); },
                                        Svg { icon: Icon::Wallet, size: 15 }
                                        "{name}"
                                    }
                                }
                            })}
                            if !held() {
                                button {
                                    r#type: "button",
                                    class: if own_card { "chip on" } else { "chip" },
                                    "aria-pressed": "{own_card}",
                                    onclick: move |_| { picked.set(AtBank::OwnCard); error.set(None); },
                                    "None"
                                }
                            }
                        }
                        span { class: "field-hint",
                            if held() {
                                "You'll find the deposit inside this card. It's paid from it and returned to it, not to other banks' cards."
                            } else if own_card {
                                "You'll find it in Savings."
                            } else {
                                "You'll find it in Savings and inside this card. You can still move money to and from any account."
                            }
                        }
                    }
                }
                if asks_amount() {
                    label { class: "field",
                        span { class: "field-label", if held() { "Amount the bank holds" } else { "Balance now" } }
                        div { class: "amount-input",
                            span { class: "currency-symbol", "{cur.symbol}" }
                            input { r#type: "text", inputmode: "decimal", placeholder: "0", value: "{opening}",
                                oninput: move |e| { opening.set(e.value()); error.set(None); } }
                        }
                    }
                } else {
                    p { class: "field-hint", "To change the balance, use ⋯ › Update balance." }
                }
                if let Some((_, card, balance_date)) = card.filter(|_| held() && has_amount) {
                    fieldset { class: "field",
                        legend { class: "field-label", "How was it paid?" }
                        div { class: "chips",
                            button {
                                r#type: "button",
                                class: if from_card() { "chip" } else { "chip on" },
                                "aria-pressed": "{!from_card()}",
                                onclick: move |_| from_card.set(false),
                                "Before I used Runway"
                            }
                            button {
                                r#type: "button",
                                class: if from_card() { "chip on" } else { "chip" },
                                "aria-pressed": "{from_card()}",
                                onclick: move |_| from_card.set(true),
                                "From {card}"
                            }
                        }
                        span { class: "field-hint",
                            if !from_card() {
                                "Your balances stay as they are."
                            } else if fixed {
                                "It's recorded as paid from {card}, whose balance stays as you set it. Not income or spending."
                            } else if paid_day.is_some_and(|d| d < balance_date) {
                                "{card}'s balance was updated after that day, so it stays the same. Not income or spending."
                            } else {
                                "It's taken off {card}'s balance. Not income or spending."
                            }
                        }
                    }
                    if from_card() {
                        label { class: "field",
                            span { class: "field-label", "Day you paid it" }
                            input { r#type: "date", max: "{today}", value: "{paid_on}",
                                oninput: move |e| { paid_on.set(e.value()); error.set(None); } }
                        }
                    }
                }
                ColorPicker { value: color, piggy: !held() }
                if let Some(msg) = error() {
                    p { class: "form-error", role: "alert", Svg { icon: Icon::Alert, size: 16 } "{msg}" }
                }
                div { class: "dialog-actions",
                    button { r#type: "button", class: "btn ghost", onclick: move |_| on_close.call(()), "Cancel" }
                    button { r#type: "submit", class: "btn primary", if id.is_some() { "Save changes" } else if held() { "Add deposit" } else { "Add account" } }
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
    let plain = use_signal(|| existing.as_ref().is_some_and(|a| a.plain_card));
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
            store.update(|d| result = d.update_debit(id, input).and_then(|_| apply_look(d, id, color(), plain())));
        } else {
            let cents = if balance().trim().is_empty() {
                0
            } else {
                match parse_amount(&balance()) {
                    Ok(v) => v,
                    Err(e) => return error.set(Some(e.to_string())),
                }
            };
            store.update(|d| result = d.add_debit(input, cents, today).and_then(|new| apply_look(d, new, color(), plain())));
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
                                option { value: "{d}", selected: first() == Some(d), "{payday_label(d)}" }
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
                                    option { value: "{d}", selected: second() == Some(d), "{payday_label(d)}" }
                                }
                            }
                        }
                    }
                }
                if first().is_some() {
                    span { class: "field-hint",
                        if salary > 0 {
                            "Runway expects {cur.format_whole(per_payday)} here, earlier when that day is a weekend or holiday. It asks you when payday is near and adds the money once you say it arrived."
                        } else {
                            "Set your take-home pay in Settings so Runway can add it here on payday."
                        }
                        if let Some(other) = salary_elsewhere.clone() {
                            " It stops going to {other}."
                        }
                    }
                }
                ColorPicker { value: color, plain, design: card_design(&name(), WalletKind::Debit) }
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
pub fn DebitBalanceDialog(id: u64, on_close: EventHandler<()>) -> Element {
    let store = use_store();
    let today = (store.today)();
    let current = {
        let data = store.data.peek();
        let saved = || {
            let s = savings_statuses(&data, YearMonth::of(today)).into_iter().find(|s| s.account_id == id)?;
            Some((s.name, s.balance))
        };
        data.debit_account(id)
            .map(|a| (a.name.clone(), finance_core::debit::debit_balance_on(&data, a, today)))
            .or_else(saved)
    };
    let fixed = store.data.peek().balances_fixed();
    let Some((name, now)) = current else { return rsx! {} };
    let mut amount = use_signal(|| cents_to_input(now.max(0)));
    let mut error = use_signal(|| None::<String>);
    let cur = PESO;
    let mut submit = move || {
        let cents = match parse_amount(&amount()) {
            Ok(v) => v,
            Err(e) => return error.set(Some(e.to_string())),
        };
        let mut result = Ok(());
        store.update(|d| {
            result = if d.debit_account(id).is_some() {
                d.set_debit_balance(id, cents, today)
            } else {
                d.set_savings_balance(id, cents, today)
            };
        });
        if let Err(e) = result {
            return error.set(Some(e.to_string()));
        }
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
                        "It's {cur.format(now)} in Runway. "
                        if fixed {
                            "It stays at what you enter until you change it again."
                        } else {
                            "Everything you've recorded so far is treated as already included."
                        }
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

/// In the paydays list.
fn payday_label(day: u8) -> String {
    match day {
        DAY_BEFORE_MONTH_END => "Day before the month ends (29 or 30)".into(),
        31 => "Last day of the month".into(),
        d => format!("The {}", ordinal(d)),
    }
}

/// After "Usually".
fn payday_name(day: u8) -> String {
    match day {
        DAY_BEFORE_MONTH_END => "the day before the month ends".into(),
        31 => "the last day of the month".into(),
        d => format!("the {}", ordinal(d)),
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
