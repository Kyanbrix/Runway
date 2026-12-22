//! Shared building blocks: month switcher, meters, dialogs, toasts and the
//! add/edit transaction sheet.

use chrono::NaiveDate;
use dioxus::prelude::*;
use finance_core::{
    PESO, model::OTHER_CATEGORY_ID,
    AppData, MoveInput, TxInput, TxKind, Withdrawal, YearMonth, card_statuses, debit_statuses,
    cents_to_input, loan_statuses, parse_amount, recent_recipients, sample_data, send_category,
};

use super::charts::slot_class;
use super::icons::{Icon, Svg};
use crate::store::{ConfirmAction, Editor, Page, Undo, use_store};

/// A page's title with the month it shows. The month is a calendar button: just
/// the icon on phones, where an earlier month is named under the title.
#[component]
pub fn MonthHead(title: String) -> Element {
    let store = use_store();
    let mut month = store.month;
    let current = YearMonth::of((store.today)());
    let mut open = use_signal(|| false);
    let showing = month().label();
    rsx! {
        PageHead { title, period: showing, current: month() == current, on_pick: move |_| open.set(true) }
        if open() {
            MonthDialog {
                title: "Choose a month",
                selected: month(),
                on_pick: move |m: Option<YearMonth>| { if let Some(m) = m { month.set(m); } open.set(false); },
                on_close: move |_| open.set(false),
            }
        }
    }
}

/// A page title with a button to change the month or year it shows.
#[component]
pub fn PageHead(title: String, period: String, current: bool, on_pick: EventHandler<()>) -> Element {
    rsx! {
        header { class: "page-head period-head",
            div {
                h1 { class: "page-title", "{title}" }
                if !current {
                    p { class: "head-period", "{period}" }
                }
            }
            button {
                class: "btn ghost period-btn",
                "aria-label": "Change what's shown: {period}",
                "aria-pressed": "{!current}",
                onclick: move |_| on_pick.call(()),
                Svg { icon: Icon::Calendar, size: 20 }
                span { "{period}" }
            }
        }
    }
}

/// Which month Transactions shows, the same one as Overview, or all of them: a
/// calendar icon (with a label when `labelled`), highlighted unless it's this
/// month.
#[component]
pub fn MonthPicker(#[props(default)] labelled: bool) -> Element {
    let store = use_store();
    let (mut month, mut all) = (store.month, store.tx_all);
    let mut open = use_signal(|| false);
    let showing = if all() { "All months".to_string() } else { month().label() };
    let current = !all() && month() == YearMonth::of((store.today)());
    rsx! {
        button {
            class: if labelled { "btn ghost period-btn" } else { "icon-btn" },
            "aria-label": "Choose month, showing {showing}",
            "aria-pressed": "{!current}",
            onclick: move |_| open.set(true),
            Svg { icon: Icon::Calendar, size: if labelled { 18 } else { 20 } }
            if labelled { "{showing}" }
        }
        if open() {
            MonthDialog {
                title: "Choose a month",
                selected: (!all()).then(&*month),
                offer_all: true,
                on_pick: move |m: Option<YearMonth>| {
                    all.set(m.is_none());
                    if let Some(m) = m { month.set(m); }
                    open.set(false);
                },
                on_close: move |_| open.set(false),
            }
        }
    }
}

/// A year of months to pick from. `only` limits it to those months.
#[component]
pub fn MonthDialog(
    title: String,
    #[props(default)] selected: Option<YearMonth>,
    #[props(default)] offer_all: bool,
    #[props(default)] only: Option<Vec<YearMonth>>,
    on_pick: EventHandler<Option<YearMonth>>,
    on_close: EventHandler<()>,
) -> Element {
    let store = use_store();
    let current = YearMonth::of((store.today)());
    let first_shown = selected.or(only.as_ref().and_then(|o| o.iter().max().copied())).unwrap_or(current);
    let mut year = use_signal(|| first_shown.year);
    let y = year();
    let last_year = only.iter().flatten().map(|m| m.year).max().unwrap_or(current.year).max(current.year);
    rsx! {
        Modal { title, on_close: move |_| on_close.call(()),
            if offer_all {
                button {
                    r#type: "button",
                    class: if selected.is_none() { "month-cell all on" } else { "month-cell all" },
                    "aria-pressed": "{selected.is_none()}",
                    onclick: move |_| on_pick.call(None),
                    "All months"
                }
            }
            div { class: "month-year",
                button { r#type: "button", class: "icon-btn", "aria-label": "Previous year", onclick: move |_| year.set(y - 1),
                    Svg { icon: Icon::ChevronLeft, size: 20 }
                }
                span { "{y}" }
                button { r#type: "button", class: "icon-btn", "aria-label": "Next year", disabled: y >= last_year, onclick: move |_| year.set(y + 1),
                    Svg { icon: Icon::ChevronRight, size: 20 }
                }
            }
            div { class: "month-grid",
                for m in (1..=12).map(|m| YearMonth::new(y, m)) {
                    button {
                        key: "{m.label()}",
                        r#type: "button",
                        class: if selected == Some(m) { "month-cell on" } else { "month-cell" },
                        "aria-pressed": "{selected == Some(m)}",
                        "aria-label": "{m.label()}",
                        disabled: only.as_ref().map_or(m > current, |o| !o.contains(&m)),
                        onclick: move |_| on_pick.call(Some(m)),
                        {m.first_day().format("%b").to_string()}
                    }
                }
            }
        }
    }
}

/// Spent vs limit. The fill colour carries state; the label always says it too.
/// The page's main "add" action. A labelled button in the page header on wide
/// screens; on phones a round floating "+" above the tab bar, within thumb reach.
#[component]
pub fn AddButton(label: String, onclick: EventHandler<MouseEvent>) -> Element {
    rsx! {
        button {
            class: "btn primary add-fab",
            "aria-label": "{label}",
            title: "{label}",
            onclick: move |e| onclick.call(e),
            Svg { icon: Icon::Plus, size: 20 }
            span { class: "add-fab-label", "{label}" }
        }
    }
}

#[component]
pub fn Meter(ratio: f64, #[props(default)] slot: Option<Option<u8>>) -> Element {
    let pct = (ratio * 100.0).clamp(0.0, 100.0);
    let state = if ratio > 1.0 {
        "critical"
    } else if ratio >= 0.85 {
        "warning"
    } else {
        "ok"
    };
    let swatch = slot.map(slot_class).unwrap_or_default();
    rsx! {
        div { class: "meter {state} {swatch}",
            div { class: "meter-fill", style: "width: {pct}%" }
        }
    }
}

#[component]
pub fn Modal(
    title: String,
    on_close: EventHandler<()>,
    children: Element,
    #[props(default)] wide: bool,
) -> Element {
    rsx! {
        div {
            class: "scrim",
            onclick: move |_| on_close.call(()),
            div {
                class: if wide { "dialog wide" } else { "dialog" },
                role: "dialog",
                "aria-modal": "true",
                "aria-label": "{title}",
                onclick: move |e| e.stop_propagation(),
                onkeydown: move |e| if e.key() == Key::Escape { on_close.call(()) },
                header { class: "dialog-head",
                    h2 { "{title}" }
                    button { class: "icon-btn", "aria-label": "Close", onclick: move |_| on_close.call(()),
                        Svg { icon: Icon::Close, size: 18 }
                    }
                }
                {children}
            }
        }
    }
}

#[component]
pub fn ConfirmDialog() -> Element {
    let store = use_store();
    let mut confirm = store.confirm;
    let Some(req) = confirm() else { return rsx! {} };
    let action = req.action;
    rsx! {
        Modal { title: req.title.clone(), on_close: move |_| confirm.set(None),
            p { class: "dialog-text", "{req.body}" }
            div { class: "dialog-actions",
                button { class: "btn ghost", onclick: move |_| confirm.set(None), "Cancel" }
                button {
                    class: "btn danger",
                    onmounted: move |e| async move { let _ = e.set_focus(true).await; },
                    onclick: move |_| {
                        confirm.set(None);
                        match action {
                            ConfirmAction::DeleteCategory(id) => {
                                let mut result = Ok(());
                                store.update(|d| result = d.delete_category(id));
                                match result {
                                    Ok(()) => store.notify("Category deleted. Its purchases moved to Other."),
                                    Err(e) => store.notify(e.to_string()),
                                }
                            }
                            ConfirmAction::DeleteMonth(month) => {
                                let mut removed = Vec::new();
                                store.update(|d| removed = d.delete_month(month));
                                let n = removed.len();
                                let what = if n == 1 { "1 transaction".to_string() } else { format!("{n} transactions") };
                                store.notify_undo(format!("{what} deleted from {}.", month.label()), Undo::Restore(removed));
                            }
                            ConfirmAction::DeleteCard(id) => {
                                store.update(|d| { let _ = d.delete_card(id); });
                                store.notify("Removed. Its purchases still count as spending.");
                            }
                            ConfirmAction::DeleteSavings(id) => {
                                store.update(|d| { let _ = d.delete_savings(id); });
                                store.notify("Account removed.");
                            }
                            ConfirmAction::DeleteLoan(id) => {
                                store.update(|d| { let _ = d.delete_loan(id); });
                                store.notify("Loan removed.");
                            }
                            ConfirmAction::DeleteGoal(id) => {
                                store.update(|d| { let _ = d.delete_goal(id); });
                                store.notify("Goal removed. The money stays in savings.");
                            }
                            ConfirmAction::DeleteSubscription(id) => {
                                store.update(|d| { let _ = d.delete_subscription(id); });
                                store.notify("Subscription removed. Charges already recorded stay in your expenses.");
                            }
                            ConfirmAction::DeleteDebit(id) => {
                                store.update(|d| { let _ = d.delete_debit(id); });
                                store.notify("Removed. Its transactions now count as cash.");
                            }
                            ConfirmAction::DeleteInstallment(id) => {
                                store.update(|d| { let _ = d.delete_installment(id); });
                                store.notify("Installment removed. Portions already billed stay in your expenses.");
                            }
                            ConfirmAction::PayOffInstallment(id) => {
                                let today = (store.today)();
                                store.update(|d| { let _ = d.pay_off_installment(id, today); });
                                store.notify("Installment paid off. The rest is on the current bill.");
                            }
                            ConfirmAction::LoadSample => {
                                let today = (store.today)();
                                store.replace(sample_data(today));
                                let mut month = store.month;
                                month.set(YearMonth::of(today));
                                store.go(Page::Overview);
                                store.notify("Sample data loaded.");
                            }
                            ConfirmAction::EraseAll => {
                                store.replace(AppData::default());
                                store.forget_advice();
                                store.forget_hidden_balances();
                                store.notify("All data erased.");
                            }
                            ConfirmAction::SignOut => store.sign_out(false),
                            ConfirmAction::SignOutUnsynced => store.sign_out(true),
                        }
                    },
                    "{req.confirm_label}"
                }
            }
        }
    }
}

#[component]
pub fn ToastHost() -> Element {
    let store = use_store();
    let mut toast = store.toast;
    let Some(t) = toast() else { return rsx! {} };
    let undo = t.undo.clone();
    rsx! {
        div { class: "toast", role: "status", "aria-live": "polite",
            span { "{t.message}" }
            if undo != Undo::None {
                button {
                    class: "btn link on-dark",
                    onclick: move |_| {
                        match undo.clone() {
                            Undo::None => {}
                            Undo::Restore(txs) => store.update(move |d| d.restore_transactions(txs)),
                            Undo::Import(ids) => store.update(move |d| d.undo_import(&ids)),
                            Undo::Salary(id) => store.update(move |d| d.undo_salary(id)),
                        }
                        toast.set(None);
                    },
                    "Undo"
                }
            }
            button { class: "icon-btn on-dark", "aria-label": "Dismiss", onclick: move |_| toast.set(None),
                Svg { icon: Icon::Close, size: 16 }
            }
        }
    }
}

/// The add/edit transaction sheet.
#[component]
pub fn TxEditor() -> Element {
    let store = use_store();
    let editor = store.editor;
    let Some(mode) = editor() else { return rsx! {} };
    rsx! { TxForm { key: "{mode:?}", mode } }
}

fn is_savings(kind: TxKind) -> bool {
    kind.is_savings()
}

#[component]
fn TxForm(mode: Editor) -> Element {
    let store = use_store();
    let mut editor = store.editor;
    let today = (store.today)();
    let selected_month = match *store.page.peek() {
        Page::Transactions if *store.tx_all.peek() => YearMonth::of(today),
        _ => (store.month)(),
    };
    // Default new entries to today, or the 1st of a past month being viewed.
    let default_date = if YearMonth::of(today) == selected_month { today } else { selected_month.first_day() };

    let existing = match mode {
        Editor::Edit(id) => store.data.peek().transactions.iter().find(|t| t.id == id).cloned(),
        _ => None,
    };
    let (init_kind, init_account, init_goal) = match (mode, &existing) {
        (Editor::New(k), _) => (k, None, None),
        (Editor::Transfer { kind, account, goal }, _) => (kind, account, goal),
        (Editor::Atm(_), _) => (TxKind::Move, None, None),
        (_, Some(t)) => (t.kind, t.account, t.goal),
        _ => (TxKind::Expense, None, None),
    };
    // A move keeps its places in `debit` and `move_to`; `account` is only for
    // cards and savings, so switching a move to an expense starts without one.
    let init_account = if init_kind == TxKind::Move { None } else { init_account };
    // Savings moves need an account: default to the only one if there's just one.
    let init_account = init_account.or_else(|| {
        let data = store.data.peek();
        match init_kind {
            k if is_savings(k) => data.savings.iter().find(|a| !a.security_deposit).map(|a| a.id),
            TxKind::CardPayment => data.cards.first().map(|c| c.id),
            k if k.is_loan() => data.loans.first().map(|l| l.id),
            _ => None,
        }
    });
    let mut kind = use_signal(|| init_kind);
    let mut amount = use_signal(|| existing.as_ref().map(|t| cents_to_input(t.amount)).unwrap_or_default());
    let mut category = use_signal(|| existing.as_ref().map(|t| t.category_id).unwrap_or(0));
    let mut date = use_signal(|| existing.as_ref().map(|t| t.date).unwrap_or(default_date).to_string());
    let mut note = use_signal(|| existing.as_ref().map(|t| t.note.clone()).unwrap_or_default());
    let mut account = use_signal(|| init_account);
    // Money moving to or from the bank defaults to where the salary lands
    // (or the only debit card); purchases default to cash.
    let init_debit = match (&existing, mode) {
        (Some(t), _) => t.debit,
        // "Move money" from an account's menu: the money leaves that account.
        (None, Editor::Transfer { kind: TxKind::Move, account: Some(from), .. } | Editor::Atm(from)) => Some(from),
        (None, _) => {
            let data = store.data.peek();
            let main = data.payday_account().or(data.debit_accounts.first()).map(|a| a.id);
            match init_kind {
                // A security deposit only moves at its own bank.
                k if is_savings(k) && data.is_security_deposit(init_account) => {
                    init_account.and_then(|id| data.deposit_debit(id))
                }
                TxKind::Expense => None,
                TxKind::Income => data.payday_account().map(|a| a.id),
                _ => main,
            }
        }
    };
    let mut debit = use_signal(|| init_debit);
    let mut goal = use_signal(|| init_goal);
    // A send is an expense to a person: the "Send" option, with a "To" name.
    let mut sending = use_signal(|| existing.as_ref().is_some_and(|t| t.recipient.is_some()));
    let mut to = use_signal(|| existing.as_ref().and_then(|t| t.recipient.clone()).unwrap_or_default());
    // Once the user taps a category, a send's name no longer changes it.
    let mut picked_category = use_signal(|| existing.is_some());
    let mut error = use_signal(|| None::<String>);
    // The "ATM" option: a move from a debit card to cash.
    let mut atm = use_signal(|| {
        matches!(mode, Editor::Atm(_))
            || existing.as_ref().is_some_and(|t| t.is_withdrawal())
    });
    // Whether the cash counts as spending right away.
    let mut cash_spent = use_signal(|| !existing.as_ref().is_some_and(|t| t.kind == TxKind::Move));
    // A move's destination (`Some(None)` = cash); unset until chosen.
    let mut move_to = use_signal(|| match mode {
        Editor::Atm(_) => Some(None),
        _ => existing.as_ref().filter(|t| t.kind == TxKind::Move).map(|t| t.account),
    });
    // What "Paid with" was before switching to Move, put back when leaving it,
    // so trying Move doesn't leave an expense on the payday account.
    let mut debit_before_move = use_signal(|| None::<Option<u64>>);
    // Changes the type, keeping the move's From/To apart from the other types'.
    let mut switch_kind = move |value: TxKind| {
        let was = kind();
        kind.set(value);
        error.set(None);
        // The savings account it came from means nothing for other types.
        if (is_savings(was) && !is_savings(value)) || (was.is_loan() && was != value) {
            account.set(None);
            goal.set(None);
        }
        if value == TxKind::Move && was != TxKind::Move {
            debit_before_move.set(Some(debit()));
            // A move starts from where the salary lands (or the first account).
            if debit().is_none() {
                let data = store.data.peek();
                debit.set(data.payday_account().or(data.debit_accounts.first()).map(|a| a.id));
            }
            if move_to() == Some(debit()) {
                move_to.set(None);
            }
        } else if was == TxKind::Move
            && value != TxKind::Move
            && let Some(before) = debit_before_move.take()
        {
            debit.set(before);
        }
    };
    let mut fee = use_signal(|| {
        existing
            .as_ref()
            .map(|t| store.data.peek().move_fee(t.id))
            .filter(|f| *f > 0)
            .map(cents_to_input)
            .unwrap_or_default()
    });

    let data = store.data.read();
    let categories = data.categories.clone();
    let cards = data.cards.clone();
    let savings = data.savings.clone();
    // Security deposits, each with the debit card at its bank.
    let deposits: Vec<(u64, String, Option<u64>)> = savings
        .iter()
        .filter(|a| a.security_deposit)
        .map(|a| (a.id, a.name.clone(), data.deposit_debit(a.id)))
        .collect();
    let loans: Vec<(u64, String)> = data.loans.iter().map(|l| (l.id, l.name.clone())).collect();
    let loan_status = account()
        .filter(|_| kind() == TxKind::LoanPayment)
        .and_then(|id| loan_statuses(&data, today).into_iter().find(|l| l.loan_id == id));
    let goals = data.goals.clone();
    let recipients = recent_recipients(&data);
    let debits: Vec<(u64, String, i64)> = debit_statuses(&data, today, YearMonth::of(today))
        .into_iter()
        .map(|a| (a.account_id, a.name, a.balance))
        .collect();
    let card_status = match (kind(), account()) {
        (TxKind::CardPayment, Some(id)) => {
            card_statuses(&data, today, selected_month).into_iter().find(|c| c.card_id == id)
        }
        _ => None,
    };
    drop(data);
    let cur = PESO;
    let is_edit = matches!(mode, Editor::Edit(_));
    // Warn when money going out of a debit card is more than it holds.
    // A move's fee leaves the same account.
    let fee_cents = if kind() == TxKind::Move { parse_amount(&fee()).unwrap_or(0).max(0) } else { 0 };
    let fixed = store.data.read().balances_fixed();
    let short_of = match (kind(), debit(), parse_amount(&amount())) {
        (k, Some(id), Ok(cents))
            if !is_edit
                && cents > 0
                && !matches!(k, TxKind::Income | TxKind::SavingsWithdrawal | TxKind::LoanReceived)
                && (k != TxKind::Expense || account().is_none()) =>
        {
            // Dated before the balance was last updated, it's in there already.
            let counted = store.data.read().debit_account(id).is_none_or(|a| date() >= a.balance_date.to_string());
            debits.iter().find(|d| d.0 == id).filter(|d| counted && !fixed && cents + fee_cents > d.2).map(|d| (d.1.clone(), d.2))
        }
        _ => None,
    };
    let k = kind();
    // Dated before a balance was set, it's only a record: say so.
    let history = {
        let involved: Vec<u64> = match k {
            TxKind::Expense if account().is_some() => account().into_iter().collect(),
            TxKind::Move => debit().into_iter().chain(move_to().flatten()).collect(),
            _ => debit().into_iter().chain(account()).collect(),
        };
        let day = date().parse::<chrono::NaiveDate>().ok().filter(|_| !fixed);
        day.map(|day| store.data.read().balances_set_after(day, &involved)).unwrap_or_default()
    };
    // Money the bank holds for a secured credit card, not savings.
    let for_deposit = is_savings(k) && savings.iter().any(|a| a.security_deposit && Some(a.id) == account());
    let deposit = deposits.iter().find(|d| for_deposit && Some(d.0) == account()).cloned();
    // The debit cards offered: for a security deposit only its own bank's,
    // plus the one already recorded.
    let recorded = existing.as_ref().and_then(|t| t.debit);
    let usable = |id: u64| deposit.as_ref().is_none_or(|d| d.2 == Some(id) || recorded == Some(id));
    // A move that goes to a savings account or security deposit.
    let to_savings = k == TxKind::SavingsDeposit && !is_savings(init_kind);
    let to_name = savings.iter().find(|a| to_savings && Some(a.id) == account()).map(|a| (a.name.clone(), a.security_deposit));
    // Income that turned out to be the user's own savings (or the other way).
    let from_savings = k == TxKind::SavingsWithdrawal && !is_savings(init_kind);
    let not_income = from_savings || k == TxKind::LoanReceived;
    let asks_source = !(savings.is_empty() && loans.is_empty())
        && (k == TxKind::Income || not_income || (is_edit && k == TxKind::SavingsWithdrawal));
    // Spending that turned out to be a loan payment (or the other way).
    let was_spending = k == TxKind::LoanPayment && init_kind == TxKind::Expense;
    let asks_loan = !loans.is_empty() && is_edit && (k == TxKind::Expense || k == TxKind::LoanPayment);
    let title = match (is_edit, k) {
        _ if from_savings && for_deposit => "Security deposit returned".to_string(),
        _ if from_savings => "Money from your savings".to_string(),
        (false, TxKind::SavingsDeposit) if for_deposit => "Add to security deposit".to_string(),
        (false, TxKind::SavingsWithdrawal) if for_deposit => "Security deposit returned".to_string(),
        (true, _) if for_deposit => "Edit security deposit".to_string(),
        (false, TxKind::Expense) if sending() => "Send money".to_string(),
        (true, TxKind::Expense) if sending() => "Edit send".to_string(),
        (false, TxKind::Expense) => "Add expense".to_string(),
        (false, TxKind::Income) => "Add income".to_string(),
        (_, TxKind::LoanReceived) => "Money you borrowed".to_string(),
        (false, TxKind::LoanPayment) => "Record loan payment".to_string(),
        (true, TxKind::LoanPayment) => "Edit loan payment".to_string(),
        (false, TxKind::CardPayment) => "Record payment".to_string(),
        (true, TxKind::CardPayment) => "Edit payment".to_string(),
        (false, TxKind::SavingsDeposit) => "Move money to savings".to_string(),
        (false, TxKind::SavingsWithdrawal) => "Take money from savings".to_string(),
        (false, TxKind::Move) if atm() => "ATM withdrawal".to_string(),
        (true, TxKind::Move) if atm() => "Edit ATM withdrawal".to_string(),
        (false, TxKind::Move) => "Move money".to_string(),
        (true, k) => format!("Edit {}", k.label().to_lowercase()),
    };
    let save_label = match is_edit {
        true => "Save changes".to_string(),
        false if k == TxKind::Move && atm() => "Add withdrawal".to_string(),
        false => title.clone(),
    };

    let places = debits.clone();
    let mut submit = move || {
        let sent_to = to().trim().to_string();
        if sending() && sent_to.is_empty() {
            return error.set(Some("Who did you send it to?".into()));
        }
        let cents = match parse_amount(&amount()) {
            Ok(c) if c > 0 => c,
            Ok(_) => return error.set(Some("Amounts must be above zero.".into())),
            Err(e) => return error.set(Some(e.to_string())),
        };
        let Ok(d) = NaiveDate::parse_from_str(&date(), "%Y-%m-%d") else {
            return error.set(Some("Pick a date.".into()));
        };
        if kind() == TxKind::Move {
            let withdrawn_from = match (atm(), debit()) {
                (true, None) => return error.set(Some("Choose which card or e-wallet you withdrew from.".into())),
                (true, from) => from,
                (false, _) => None,
            };
            let Some(to_place) = move_to() else {
                return error.set(Some("Choose where the money went.".into()));
            };
            let fee_cents = match fee().trim() {
                "" => 0,
                text => match parse_amount(text) {
                    Ok(c) => c,
                    Err(e) => return error.set(Some(format!("Fee: {e}"))),
                },
            };
            let input = MoveInput { from: debit(), to: to_place, amount: cents, fee: fee_cents, date: d, note: note() };
            let mut result = Ok(());
            match mode {
                _ if withdrawn_from.is_some() => {
                    let id = if let Editor::Edit(id) = mode { Some(id) } else { None };
                    let category = if category() == 0 { OTHER_CATEGORY_ID } else { category() };
                    let input = Withdrawal {
                        from: withdrawn_from.unwrap_or_default(),
                        amount: cents,
                        fee: fee_cents,
                        date: d,
                        note: note(),
                        spent: cash_spent().then_some(category),
                    };
                    store.update(|data| result = data.save_withdrawal(id, input).map(|_| ()));
                }
                Editor::Edit(id) => store.update(|data| result = data.update_move(id, input)),
                _ => store.update(|data| result = data.record_move(input).map(|_| ())),
            }
            match result {
                Ok(()) => {
                    editor.set(None);
                    let place = to_place
                        .and_then(|id| places.iter().find(|d| d.0 == id).map(|d| d.1.clone()))
                        .unwrap_or_else(|| "cash".into());
                    store.notify(if is_edit {
                        "Changes saved.".to_string()
                    } else if atm() {
                        format!("{} withdrawn.", cur.format(cents))
                    } else {
                        format!("{} moved to {place}.", cur.format(cents))
                    });
                }
                Err(e) => error.set(Some(e.to_string())),
            }
            return;
        }
        if kind() == TxKind::Expense && category() == 0 {
            return error.set(Some("Choose a category.".into()));
        }
        let input = TxInput {
            kind: kind(),
            amount: cents,
            category_id: category(),
            date: d,
            note: note(),
            account: account(),
            goal: goal().filter(|_| !for_deposit),
            debit: debit(),
            recipient: sending().then(|| sent_to.clone()),
        };
        let mut result = Ok(());
        match mode {
            Editor::Edit(id) => store.update(|data| result = data.update_transaction(id, input)),
            _ => store.update(|data| result = data.add_transaction(input).map(|_| ())),
        }
        match result {
            Ok(()) => {
                editor.set(None);
                let msg = if is_edit {
                    "Changes saved.".to_string()
                } else if sending() {
                    format!("{} sent to {sent_to}.", cur.format(cents))
                } else {
                    match kind() {
                        TxKind::Expense => format!("Expense of {} added.", cur.format(cents)),
                        TxKind::Income => format!("Income of {} added.", cur.format(cents)),
                        TxKind::CardPayment => format!("Payment of {} recorded.", cur.format(cents)),
                        TxKind::LoanReceived => format!("{} borrowed added.", cur.format(cents)),
                        TxKind::LoanPayment => format!("Loan payment of {} recorded.", cur.format(cents)),
                        TxKind::SavingsDeposit if for_deposit => format!("{} added to the security deposit.", cur.format(cents)),
                        TxKind::SavingsWithdrawal if for_deposit => format!("{} of the security deposit returned.", cur.format(cents)),
                        TxKind::SavingsDeposit => format!("{} moved to savings.", cur.format(cents)),
                        TxKind::SavingsWithdrawal => format!("{} taken from savings.", cur.format(cents)),
                        TxKind::Move => format!("{} moved.", cur.format(cents)),
                    }
                };
                store.notify(msg);
            }
            Err(e) => error.set(Some(e.to_string())),
        }
    };

    let kind_option = move |value: TxKind, label: &'static str, icon: Icon| {
        let on = (kind() == value || (not_income && value == TxKind::Income) || (was_spending && value == TxKind::Expense) || (to_savings && value == TxKind::Move)) && !sending() && !(k == TxKind::Move && atm());
        rsx! {
            button {
                r#type: "button",
                role: "radio",
                "aria-checked": "{on}",
                class: if on { "seg-opt on" } else { "seg-opt" },
                onclick: move |_| {
                    switch_kind(value);
                    sending.set(false);
                    // Leaving "ATM" for "Move": where it went is open again.
                    if atm.replace(false) {
                        move_to.set(None);
                    }
                },
                Svg { icon, size: 16 }
                "{label}"
            }
        }
    };

    rsx! {
        Modal { title: title.clone(), on_close: move |_| editor.set(None),
            form {
                class: "tx-form",
                onsubmit: move |e| {
                    e.prevent_default();
                    submit();
                },
                if not_income || was_spending || to_savings || matches!(k, TxKind::Expense | TxKind::Income | TxKind::Move) {
                    div { class: "segmented five", role: "radiogroup", "aria-label": "Type",
                        {kind_option(TxKind::Expense, "Expense", Icon::Minus)}
                        {kind_option(TxKind::Income, "Income", Icon::Plus)}
                        button {
                            r#type: "button",
                            role: "radio",
                            "aria-checked": "{sending()}",
                            class: if sending() { "seg-opt on" } else { "seg-opt" },
                            onclick: move |_| {
                                switch_kind(TxKind::Expense);
                                sending.set(true);
                                atm.set(false);
                                if !picked_category()
                                    && let Some(c) = send_category(&store.data.peek(), &to())
                                {
                                    category.set(c);
                                }
                            },
                            Svg { icon: Icon::ArrowUp, size: 16 }
                            "Send"
                        }
                        {kind_option(TxKind::Move, "Move", Icon::Repeat)}
                        button {
                            r#type: "button",
                            role: "radio",
                            "aria-checked": "{k == TxKind::Move && atm()}",
                            "aria-label": "ATM withdrawal",
                            class: if k == TxKind::Move && atm() { "seg-opt on" } else { "seg-opt" },
                            onclick: move |_| {
                                switch_kind(TxKind::Move);
                                sending.set(false);
                                atm.set(true);
                                move_to.set(Some(None));
                                if debit().is_none() {
                                    let data = store.data.peek();
                                    debit.set(data.payday_account().or(data.debit_accounts.first()).map(|a| a.id));
                                }
                            },
                            Svg { icon: Icon::Card, size: 16 }
                            "ATM"
                        }
                    }
                } else if is_savings(k) {
                    div { class: "segmented", role: "radiogroup", "aria-label": "Direction",
                        {kind_option(TxKind::SavingsDeposit, "Put in", Icon::Plus)}
                        {kind_option(TxKind::SavingsWithdrawal, "Take out", Icon::Minus)}
                    }
                }
                if sending() {
                    label { class: "field",
                        span { class: "field-label", "To" }
                        input {
                            r#type: "text",
                            list: "recent-recipients",
                            autocomplete: "off",
                            autocapitalize: "words",
                            placeholder: "Name, e.g. Mama",
                            maxlength: "60",
                            value: "{to}",
                            oninput: move |e| {
                                to.set(e.value());
                                error.set(None);
                            },
                            // A name picked or typed: use the category last used for them.
                            onchange: move |e| {
                                if !picked_category()
                                    && let Some(c) = send_category(&store.data.peek(), &e.value())
                                {
                                    category.set(c);
                                }
                            },
                        }
                        datalist { id: "recent-recipients",
                            for name in recipients.iter() {
                                option { key: "{name}", value: "{name}" }
                            }
                        }
                    }
                }
                label { class: "field amount-field",
                    span { class: "field-label", "Amount" }
                    div { class: "amount-input",
                        span { class: "currency-symbol", "{cur.symbol}" }
                        input {
                            r#type: "text",
                            inputmode: "decimal",
                            placeholder: "0.00",
                            value: "{amount}",
                            "aria-invalid": "{error().is_some()}",
                            onmounted: move |e| async move { let _ = e.set_focus(true).await; },
                            oninput: move |e| {
                                amount.set(e.value());
                                error.set(None);
                            },
                        }
                    }
                }

                if asks_loan || k == TxKind::LoanPayment {
                    fieldset { class: "field",
                        legend { class: "field-label", if asks_loan { "Is it a loan payment?" } else { "Which loan" } }
                        div { class: "chips",
                            if asks_loan {
                                button {
                                    r#type: "button",
                                    class: if k == TxKind::Expense { "chip on" } else { "chip" },
                                    "aria-pressed": "{k == TxKind::Expense}",
                                    onclick: move |_| {
                                        switch_kind(TxKind::Expense);
                                        sending.set(!to().trim().is_empty());
                                    },
                                    "No, it's spending"
                                }
                            }
                            {loans.iter().map(|(id, name)| {
                                let id = *id;
                                let on = k == TxKind::LoanPayment && account() == Some(id);
                                rsx! {
                                    button {
                                        key: "p{id}",
                                        r#type: "button",
                                        class: if on { "chip on" } else { "chip" },
                                        "aria-pressed": "{on}",
                                        onclick: move |_| {
                                            switch_kind(TxKind::LoanPayment);
                                            sending.set(false);
                                            account.set(Some(id));
                                        },
                                        if asks_loan { "Yes: {name}" } else { "{name}" }
                                    }
                                }
                            })}
                        }
                        if k == TxKind::LoanPayment {
                            span { class: "field-hint", "Paying a loan back isn't spending. It's set aside from your monthly plan instead." }
                        }
                    }
                    if let Some(l) = loan_status.filter(|l| !is_edit && l.left > 0) {
                        div { class: "quick-fill",
                            if let Some(due) = l.overdue.or(l.next).map(|(_, a)| a) {
                                button { r#type: "button", class: "btn ghost small", onclick: move |_| amount.set(cents_to_input(due)),
                                    if l.overdue.is_some() { "Overdue {cur.format(due)}" } else { "This payment {cur.format(due)}" }
                                }
                                if due != l.left {
                                    button { r#type: "button", class: "btn ghost small", onclick: move |_| amount.set(cents_to_input(l.left)),
                                        "All that's left {cur.format(l.left)}"
                                    }
                                }
                            }
                        }
                    }
                }

                if k == TxKind::Move && atm() {
                    fieldset { class: "field",
                        legend { class: "field-label", "Count it as spending?" }
                        div { class: "chips",
                            for (value, label) in [(true, "Yes, all of it"), (false, "No, I'll add what I buy")] {
                                button {
                                    key: "{label}",
                                    r#type: "button",
                                    class: if cash_spent() == value { "chip on" } else { "chip" },
                                    "aria-pressed": "{cash_spent() == value}",
                                    onclick: move |_| cash_spent.set(value),
                                    "{label}"
                                }
                            }
                        }
                        span { class: "field-hint block",
                            if cash_spent() {
                                "Don't also add what you buy with this cash, or it counts twice."
                            } else {
                                "Add each thing you buy with it as an expense paid with Cash."
                            }
                        }
                    }
                }
                if k == TxKind::Expense || (k == TxKind::Move && atm() && cash_spent()) {
                    fieldset { class: "field",
                        legend { class: "field-label", "Category" }
                        div { class: "chips",
                            {categories.iter().map(|c| {
                                let id = c.id;
                                let on = category() == id || (category() == 0 && k == TxKind::Move && id == OTHER_CATEGORY_ID);
                                let swatch = slot_class(c.color_slot);
                                rsx! {
                                    button {
                                        key: "{id}",
                                        r#type: "button",
                                        class: if on { "chip on" } else { "chip" },
                                        "aria-pressed": "{on}",
                                        onclick: move |_| {
                                            category.set(id);
                                            picked_category.set(true);
                                            error.set(None);
                                        },
                                        span { class: "swatch {swatch}" }
                                        "{c.name}"
                                    }
                                }
                            })}
                        }
                    }
                }
                if k == TxKind::Expense {
                    if !cards.is_empty() || !debits.is_empty() {
                        fieldset { class: "field",
                            legend { class: "field-label", if sending() { "Sent from" } else { "Paid with" } }
                            div { class: "chips",
                                button {
                                    r#type: "button",
                                    class: if account().is_none() && debit().is_none() { "chip on" } else { "chip" },
                                    "aria-pressed": "{account().is_none() && debit().is_none()}",
                                    onclick: move |_| { account.set(None); debit.set(None); },
                                    "Cash"
                                }
                                {debits.iter().map(|(id, name, _)| {
                                    let id = *id;
                                    let on = account().is_none() && debit() == Some(id);
                                    rsx! {
                                        button {
                                            key: "d{id}",
                                            r#type: "button",
                                            class: if on { "chip on" } else { "chip" },
                                            "aria-pressed": "{on}",
                                            onclick: move |_| { account.set(None); debit.set(Some(id)); },
                                            Svg { icon: Icon::Wallet, size: 15 }
                                            "{name}"
                                        }
                                    }
                                })}
                                {cards.iter().map(|c| {
                                    let id = c.id;
                                    let on = account() == Some(id);
                                    rsx! {
                                        button {
                                            key: "{id}",
                                            r#type: "button",
                                            class: if on { "chip on" } else { "chip" },
                                            "aria-pressed": "{on}",
                                            onclick: move |_| { account.set(Some(id)); debit.set(None); },
                                            Svg { icon: Icon::Card, size: 15 }
                                            "{c.name}"
                                        }
                                    }
                                })}
                            }
                        }
                    }
                }

                if k == TxKind::CardPayment {
                    fieldset { class: "field",
                        legend { class: "field-label", "Which bill" }
                        div { class: "chips",
                            {cards.iter().map(|c| {
                                let id = c.id;
                                let on = account() == Some(id);
                                rsx! {
                                    button {
                                        key: "{id}",
                                        r#type: "button",
                                        class: if on { "chip on" } else { "chip" },
                                        "aria-pressed": "{on}",
                                        onclick: move |_| {
                                            account.set(Some(id));
                                            error.set(None);
                                        },
                                        Svg { icon: Icon::Card, size: 15 }
                                        "{c.name}"
                                    }
                                }
                            })}
                        }
                    }
                    if let Some(c) = card_status {
                        div { class: "quick-fill",
                            if c.amount_due > 0 {
                                button {
                                    r#type: "button",
                                    class: "btn ghost small",
                                    onclick: move |_| amount.set(cents_to_input(c.amount_due)),
                                    if c.statement_open { "Bill so far {cur.format(c.amount_due)}" } else { "Statement {cur.format(c.amount_due)}" }
                                }
                            }
                            if c.balance > 0 && c.balance != c.amount_due {
                                button {
                                    r#type: "button",
                                    class: "btn ghost small",
                                    onclick: move |_| amount.set(cents_to_input(c.balance)),
                                    "Full balance {cur.format(c.balance)}"
                                }
                            }
                            p { class: "field-hint",
                                "Paying a bill doesn't count as spending. The purchases already did."
                            }
                        }
                    }
                }

                if asks_source {
                    fieldset { class: "field",
                        legend { class: "field-label", "Where did it come from?" }
                        div { class: "chips",
                            button {
                                r#type: "button",
                                class: if k == TxKind::Income { "chip on" } else { "chip" },
                                "aria-pressed": "{k == TxKind::Income}",
                                onclick: move |_| switch_kind(TxKind::Income),
                                "New money (income)"
                            }
                            {savings.iter().filter(|a| {
                                // A deposit comes back only to its own bank.
                                debit().is_none_or(|d| deposits.iter().all(|x| x.0 != a.id || x.2 == Some(d)) || account() == Some(a.id))
                            }).map(|a| {
                                let id = a.id;
                                let on = k == TxKind::SavingsWithdrawal && account() == Some(id);
                                rsx! {
                                    button {
                                        key: "s{id}",
                                        r#type: "button",
                                        class: if on { "chip on" } else { "chip" },
                                        "aria-pressed": "{on}",
                                        onclick: move |_| {
                                            switch_kind(TxKind::SavingsWithdrawal);
                                            account.set(Some(id));
                                        },
                                        if a.security_deposit { "Security deposit: {a.name}" } else { "My savings: {a.name}" }
                                    }
                                }
                            })}
                            {loans.iter().map(|(id, name)| {
                                let id = *id;
                                let on = k == TxKind::LoanReceived && account() == Some(id);
                                rsx! {
                                    button {
                                        key: "l{id}",
                                        r#type: "button",
                                        class: if on { "chip on" } else { "chip" },
                                        "aria-pressed": "{on}",
                                        onclick: move |_| {
                                            switch_kind(TxKind::LoanReceived);
                                            account.set(Some(id));
                                        },
                                        "Borrowed: {name}"
                                    }
                                }
                            })}
                        }
                        if k == TxKind::LoanReceived {
                            span { class: "field-hint", "You pay it back, so it isn't income." }
                        }
                        if k == TxKind::SavingsWithdrawal {
                            span { class: "field-hint", if for_deposit { "Your own money coming back, so it isn't income." } else { "Your own money, so it isn't income. It's taken off that savings balance." } }
                        }
                    }
                }
                if is_savings(k) {
                    if savings.iter().filter(|a| !a.security_deposit).count() > 1 && !asks_source && !for_deposit && !to_savings {
                        fieldset { class: "field",
                            legend { class: "field-label", "Savings account" }
                            div { class: "chips",
                                {savings.iter().filter(|a| !a.security_deposit).map(|a| {
                                    let id = a.id;
                                    let on = account() == Some(id);
                                    rsx! {
                                        button {
                                            key: "{id}",
                                            r#type: "button",
                                            class: if on { "chip on" } else { "chip" },
                                            "aria-pressed": "{on}",
                                            onclick: move |_| account.set(Some(id)),
                                            "{a.name}"
                                        }
                                    }
                                })}
                            }
                        }
                    }
                    if !goals.is_empty() && !for_deposit {
                        label { class: "field",
                            span { class: "field-label", "For goal (optional)" }
                            select {
                                value: goal().map(|g| g.to_string()).unwrap_or_default(),
                                onchange: move |e| goal.set(e.value().parse().ok()),
                                option { value: "", "No specific goal" }
                                {goals.iter().map(|g| rsx! { option { key: "{g.id}", value: "{g.id}", "{g.name}" } })}
                            }
                        }
                    }
                }

                if let Some((name, held)) = to_name {
                    fieldset { class: "field",
                        legend { class: "field-label", "To" }
                        div { class: "chips",
                            button { r#type: "button", class: "chip on", "aria-pressed": "true", Svg { icon: if held { Icon::Lock } else { Icon::PiggyBank }, size: 15 } "{name}" }
                            button { r#type: "button", class: "chip", "aria-pressed": "false", onclick: move |_| switch_kind(TxKind::Move), "Somewhere else" }
                        }
                    }
                }
                if k == TxKind::Move {
                    fieldset { class: "field",
                        legend { class: "field-label", if atm() { "Withdrawn from" } else { "From" } }
                        div { class: "chips",
                            if !atm() {
                                button {
                                    r#type: "button",
                                    class: if debit().is_none() { "chip on" } else { "chip" },
                                    "aria-pressed": "{debit().is_none()}",
                                    onclick: move |_| {
                                        debit.set(None);
                                        if move_to() == Some(None) { move_to.set(None); }
                                        error.set(None);
                                    },
                                    "Cash"
                                }
                            }
                            {debits.iter().map(|(id, name, balance)| {
                                let id = *id;
                                let on = debit() == Some(id);
                                rsx! {
                                    button {
                                        key: "f{id}",
                                        r#type: "button",
                                        class: if on { "chip on" } else { "chip" },
                                        "aria-pressed": "{on}",
                                        onclick: move |_| {
                                            debit.set(Some(id));
                                            if move_to() == Some(Some(id)) { move_to.set(None); }
                                            error.set(None);
                                        },
                                        "{name} "
                                        span { class: "chip-note", "{cur.format_whole(*balance)}" }
                                    }
                                }
                            })}
                        }
                    }
                    if atm() {
                        if debits.is_empty() {
                            p { class: "field-hint", "Add your debit card or e-wallet on the Cards page first." }
                        }
                    } else {
                        fieldset { class: "field",
                            legend { class: "field-label", "To" }
                            div { class: "chips",
                                if debit().is_some() {
                                    button {
                                        r#type: "button",
                                        class: if move_to() == Some(None) { "chip on" } else { "chip" },
                                        "aria-pressed": "{move_to() == Some(None)}",
                                        onclick: move |_| { move_to.set(Some(None)); error.set(None); },
                                        "Cash"
                                    }
                                }
                                {debits.iter().filter(|d| Some(d.0) != debit()).map(|(id, name, balance)| {
                                    let id = *id;
                                    let on = move_to() == Some(Some(id));
                                    rsx! {
                                        button {
                                            key: "t{id}",
                                            r#type: "button",
                                            class: if on { "chip on" } else { "chip" },
                                            "aria-pressed": "{on}",
                                            onclick: move |_| { move_to.set(Some(Some(id))); error.set(None); },
                                            "{name} "
                                            span { class: "chip-note", "{cur.format_whole(*balance)}" }
                                        }
                                    }
                                })}
                            }
                            {
                                // Savings take money from anywhere, a security deposit only
                                // from the debit card at its bank.
                                let from = debit();
                                let here: Vec<(u64, String, bool)> = savings
                                    .iter()
                                    .filter(|a| deposits.iter().all(|d| d.0 != a.id || (from.is_some() && d.2 == from)))
                                    .map(|a| (a.id, a.name.clone(), a.security_deposit))
                                    .collect();
                                rsx! {
                                    if !here.is_empty() {
                                        div { class: "chips",
                                            for (id, name, held) in here {
                                                button {
                                                    key: "h{id}",
                                                    r#type: "button",
                                                    class: "chip",
                                                    "aria-pressed": "false",
                                                    onclick: move |_| {
                                                        switch_kind(TxKind::SavingsDeposit);
                                                        debit.set(from);
                                                        account.set(Some(id));
                                                    },
                                                    Svg { icon: if held { Icon::Lock } else { Icon::PiggyBank }, size: 15 }
                                                    if held { "Security deposit: {name}" } else { "{name}" }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            if debits.is_empty() {
                                span { class: "field-hint", "Add a bank account or e-wallet on the Cards page to move money into it." }
                            }
                        }
                    }
                    label { class: "field",
                        span { class: "field-label", if atm() { "ATM fee (optional)" } else { "Fee (optional)" } }
                        div { class: "amount-input compact",
                            span { class: "currency-symbol", "{cur.symbol}" }
                            input {
                                r#type: "text",
                                inputmode: "decimal",
                                placeholder: "0.00",
                                value: "{fee}",
                                oninput: move |e| { fee.set(e.value()); error.set(None); },
                            }
                        }
                        span { class: "field-hint",
                            if atm() {
                                "Always counts as spending."
                            } else {
                                "Counts as spending, from the same place."
                            }
                        }
                    }
                }
                if k != TxKind::Expense && k != TxKind::Move && !debits.is_empty() {
                    fieldset { class: "field",
                        legend { class: "field-label",
                            match k {
                                TxKind::Income | TxKind::LoanReceived => "Received in",
                                TxKind::SavingsWithdrawal => "Moved into",
                                _ => "Paid from",
                            }
                        }
                        div { class: "chips",
                            button {
                                r#type: "button",
                                class: if debit().is_none() { "chip on" } else { "chip" },
                                "aria-pressed": "{debit().is_none()}",
                                onclick: move |_| debit.set(None),
                                "Cash"
                            }
                            {debits.iter().filter(|d| usable(d.0)).map(|(id, name, balance)| {
                                let id = *id;
                                let on = debit() == Some(id);
                                rsx! {
                                    button {
                                        key: "d{id}",
                                        r#type: "button",
                                        class: if on { "chip on" } else { "chip" },
                                        "aria-pressed": "{on}",
                                        onclick: move |_| debit.set(Some(id)),
                                        Svg { icon: Icon::Wallet, size: 15 }
                                        "{name} "
                                        span { class: "chip-note", "{cur.format_whole(*balance)}" }
                                    }
                                }
                            })}
                        }
                        if let Some((_, _, bank)) = &deposit {
                            span { class: "field-hint",
                                if bank.is_some() {
                                    "Only the debit card at the same bank. Your own money, so it's not income or spending."
                                } else {
                                    "To use a debit card, open the deposit, tap ⋯, then Edit, and choose the one at the same bank."
                                }
                            }
                        }
                    }
                }
                if let Some((name, balance)) = short_of {
                    p { class: "inline-alert warning",
                        Svg { icon: Icon::Alert, size: 16 }
                        "That's more than {name} holds ({cur.format(balance)})."
                    }
                }

                div { class: "field-row",
                    label { class: "field",
                        span { class: "field-label", "Date" }
                        input { r#type: "date", value: "{date}", oninput: move |e| date.set(e.value()) }
                    }
                    label { class: "field grow",
                        span { class: "field-label", "Note (optional)" }
                        input {
                            r#type: "text",
                            placeholder: match k {
                                TxKind::Expense => "What was it for?",
                                TxKind::Income => "Where did it come from?",
                                TxKind::Move if atm() => "e.g. Which ATM",
                                TxKind::Move => "e.g. Cash in for bills",
                                _ => "Anything to remember",
                            },
                            maxlength: "120",
                            value: "{note}",
                            oninput: move |e| note.set(e.value()),
                        }
                    }
                }
                match history.as_slice() {
                    [] => rsx! {},
                    [(name, on)] => rsx! {
                        p { class: "field-hint", "This is from before you set {name} ({on.format(\"%b %-d\")}), so its balance won't change." }
                    },
                    [(a, _), (b, _), ..] => rsx! {
                        p { class: "field-hint", "This is from before you set {a} and {b}, so their balances won't change." }
                    },
                }
                if fixed {
                    p { class: "field-hint",
                        if matches!(k, TxKind::CardPayment | TxKind::LoanPayment) {
                            "This lowers what you owe. Your other balances stay as you set them."
                        } else {
                            "This is for your records. Your balances stay as you set them."
                        }
                    }
                }
                if let Some(msg) = error() {
                    p { class: "form-error", role: "alert",
                        Svg { icon: Icon::Alert, size: 16 }
                        "{msg}"
                    }
                }
                div { class: "dialog-actions",
                    if let Editor::Edit(id) = mode {
                        button {
                            r#type: "button",
                            class: "btn ghost danger-text push-left",
                            onclick: move |_| {
                                let mut removed = Vec::new();
                                store.update(|d| removed = d.delete_transaction(id));
                                editor.set(None);
                                store.notify_undo("Transaction deleted.", Undo::Restore(removed));
                            },
                            Svg { icon: Icon::Trash, size: 16 }
                            "Delete"
                        }
                    }
                    button { r#type: "button", class: "btn ghost", onclick: move |_| editor.set(None), "Cancel" }
                    button { r#type: "submit", class: "btn primary", "{save_label}" }
                }
            }
        }
    }
}
