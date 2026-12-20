//! Shared building blocks: month switcher, meters, dialogs, toasts and the
//! add/edit transaction sheet.

use chrono::NaiveDate;
use dioxus::prelude::*;
use finance_core::{
    PESO,
    AppData, MoveInput, TxInput, TxKind, YearMonth, card_statuses, debit_statuses,
    cents_to_input, parse_amount, recent_recipients, sample_data, send_category,
};

use super::charts::slot_class;
use super::icons::{Icon, Svg};
use crate::store::{ConfirmAction, Editor, Page, use_store};

#[component]
pub fn MonthSwitcher() -> Element {
    let store = use_store();
    let mut month = store.month;
    let current = YearMonth::of((store.today)());
    let label = month().label();
    let at_current = month() >= current;
    rsx! {
        div { class: "month-switcher", role: "group", "aria-label": "Choose month",
            button {
                class: "icon-btn",
                "aria-label": "Previous month",
                onclick: move |_| month.set(month().prev()),
                Svg { icon: Icon::ChevronLeft, size: 18 }
            }
            span { class: "month-label", "{label}" }
            button {
                class: "icon-btn",
                "aria-label": "Next month",
                disabled: at_current,
                onclick: move |_| month.set(month().next()),
                Svg { icon: Icon::ChevronRight, size: 18 }
            }
            if !at_current {
                button { class: "btn ghost small", onclick: move |_| month.set(current), "This month" }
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
                            ConfirmAction::DeleteCard(id) => {
                                store.update(|d| { let _ = d.delete_card(id); });
                                store.notify("Card removed. Its purchases still count as spending.");
                            }
                            ConfirmAction::DeleteSavings(id) => {
                                store.update(|d| { let _ = d.delete_savings(id); });
                                store.notify("Savings account removed.");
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
                                store.notify("Installment paid off. The rest is on this card's current bill.");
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
            if !undo.is_empty() {
                button {
                    class: "btn link on-dark",
                    onclick: move |_| {
                        let txs = undo.clone();
                        store.update(move |d| d.restore_transactions(txs));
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
    matches!(kind, TxKind::SavingsDeposit | TxKind::SavingsWithdrawal)
}

#[component]
fn TxForm(mode: Editor) -> Element {
    let store = use_store();
    let mut editor = store.editor;
    let today = (store.today)();
    let selected_month = (store.month)();
    // Default new entries to today, or the 1st of a past month being viewed.
    let default_date = if YearMonth::of(today) == selected_month { today } else { selected_month.first_day() };

    let existing = match mode {
        Editor::Edit(id) => store.data.peek().transactions.iter().find(|t| t.id == id).cloned(),
        _ => None,
    };
    let (init_kind, init_account, init_goal) = match (mode, &existing) {
        (Editor::New(k), _) => (k, None, None),
        (Editor::Transfer { kind, account, goal }, _) => (kind, account, goal),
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
            k if is_savings(k) => data.savings.first().map(|a| a.id),
            TxKind::CardPayment => data.cards.first().map(|c| c.id),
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
        (None, Editor::Transfer { kind: TxKind::Move, account: Some(from), .. }) => Some(from),
        (None, _) => {
            let data = store.data.peek();
            let main = data.payday_account().or(data.debit_accounts.first()).map(|a| a.id);
            match init_kind {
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
    // A move's destination (`Some(None)` = cash); unset until chosen.
    let mut move_to = use_signal(|| existing.as_ref().filter(|t| t.kind == TxKind::Move).map(|t| t.account));
    // What "Paid with" was before switching to Move, put back when leaving it,
    // so trying Move doesn't leave an expense on the payday account.
    let mut debit_before_move = use_signal(|| None::<Option<u64>>);
    // Changes the type, keeping the move's From/To apart from the other types'.
    let mut switch_kind = move |value: TxKind| {
        let was = kind();
        kind.set(value);
        error.set(None);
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
    let short_of = match (kind(), debit(), parse_amount(&amount())) {
        (k, Some(id), Ok(cents))
            if !is_edit
                && cents > 0
                && !matches!(k, TxKind::Income | TxKind::SavingsWithdrawal)
                && (k != TxKind::Expense || account().is_none()) =>
        {
            debits.iter().find(|d| d.0 == id).filter(|d| cents + fee_cents > d.2).map(|d| (d.1.clone(), d.2))
        }
        _ => None,
    };
    let k = kind();
    let title = match (is_edit, k) {
        (false, TxKind::Expense) if sending() => "Send money".to_string(),
        (true, TxKind::Expense) if sending() => "Edit send".to_string(),
        (false, TxKind::Expense) => "Add expense".to_string(),
        (false, TxKind::Income) => "Add income".to_string(),
        (false, TxKind::CardPayment) => "Record card payment".to_string(),
        (false, TxKind::SavingsDeposit) => "Move money to savings".to_string(),
        (false, TxKind::SavingsWithdrawal) => "Take money from savings".to_string(),
        (false, TxKind::Move) => "Move money".to_string(),
        (true, k) => format!("Edit {}", k.label().to_lowercase()),
    };
    let save_label = if is_edit { "Save changes".to_string() } else { title.clone() };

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
            goal: goal(),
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
                        TxKind::CardPayment => format!("Card payment of {} recorded.", cur.format(cents)),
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
        let on = kind() == value && !sending();
        rsx! {
            button {
                r#type: "button",
                role: "radio",
                "aria-checked": "{on}",
                class: if on { "seg-opt on" } else { "seg-opt" },
                onclick: move |_| {
                    switch_kind(value);
                    sending.set(false);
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
                if matches!(k, TxKind::Expense | TxKind::Income | TxKind::Move) {
                    div { class: "segmented four", role: "radiogroup", "aria-label": "Type",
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

                if k == TxKind::Expense {
                    fieldset { class: "field",
                        legend { class: "field-label", "Category" }
                        div { class: "chips",
                            {categories.iter().map(|c| {
                                let id = c.id;
                                let on = category() == id;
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
                        legend { class: "field-label", "Card" }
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
                                "Card payments don't count as spending. The purchases already did."
                            }
                        }
                    }
                }

                if is_savings(k) {
                    if savings.len() > 1 {
                        fieldset { class: "field",
                            legend { class: "field-label", "Savings account" }
                            div { class: "chips",
                                {savings.iter().map(|a| {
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
                    if !goals.is_empty() {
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

                if k == TxKind::Move {
                    fieldset { class: "field",
                        legend { class: "field-label", "From" }
                        div { class: "chips",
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
                        if debits.is_empty() {
                            span { class: "field-hint", "Add a bank account or e-wallet on the Cards page to move money into it." }
                        }
                    }
                    label { class: "field",
                        span { class: "field-label", "Fee (optional)" }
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
                        span { class: "field-hint", "Counts as spending, from the same place." }
                    }
                }
                if k != TxKind::Expense && k != TxKind::Move && !debits.is_empty() {
                    fieldset { class: "field",
                        legend { class: "field-label",
                            match k {
                                TxKind::Income => "Received in",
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
                            {debits.iter().map(|(id, name, balance)| {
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
                                TxKind::Move => "e.g. Cash in for bills",
                                _ => "Anything to remember",
                            },
                            maxlength: "120",
                            value: "{note}",
                            oninput: move |e| note.set(e.value()),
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
                                store.notify_undo("Transaction deleted.", removed);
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
