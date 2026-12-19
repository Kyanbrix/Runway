//! Shared building blocks: month switcher, meters, dialogs, toasts and the
//! add/edit transaction sheet.

use chrono::NaiveDate;
use dioxus::prelude::*;
use finance_core::{
    PESO,
    AppData, Insight, InsightAction, Severity, TxInput, TxKind, YearMonth, card_statuses, debit_statuses,
    cents_to_input, parse_amount, sample_data,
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

pub fn severity_icon(s: Severity) -> Icon {
    match s {
        Severity::Critical => Icon::AlertOctagon,
        Severity::Warning => Icon::Alert,
        Severity::Tip => Icon::Bulb,
        Severity::Good => Icon::Check,
    }
}

pub fn severity_class(s: Severity) -> &'static str {
    match s {
        Severity::Critical => "critical",
        Severity::Warning => "warning",
        Severity::Tip => "tip",
        Severity::Good => "good",
    }
}

#[component]
pub fn InsightItem(insight: Insight) -> Element {
    let store = use_store();
    let class = severity_class(insight.severity);
    let icon = severity_icon(insight.severity);
    let label = insight.severity.label();
    let action = insight.action.map(|a| match a {
        InsightAction::OpenSettings => ("Open settings", a),
        InsightAction::AddExpense => ("Add expense", a),
        InsightAction::SuggestBudgets => ("Review budgets", a),
        InsightAction::ShowCategory(_) => ("See purchases", a),
        InsightAction::RecordPayment(_) => ("Record a payment", a),
        InsightAction::OpenAccounts => ("Open cards & savings", a),
        InsightAction::OpenGoals => ("Open goals", a),
        InsightAction::OpenSubscriptions => ("Review subscriptions", a),
    });
    rsx! {
        article { class: "insight {class}",
            div { class: "insight-badge",
                Svg { icon, size: 18 }
                span { "{label}" }
            }
            div { class: "insight-body",
                h3 { "{insight.title}" }
                p { "{insight.detail}" }
                if let Some((text, act)) = action {
                    button {
                        class: "btn link",
                        onclick: move |_| {
                            let mut editor = store.editor;
                            match act {
                                InsightAction::OpenSettings => store.go(Page::Settings),
                                InsightAction::AddExpense => editor.set(Some(Editor::New(TxKind::Expense))),
                                InsightAction::SuggestBudgets => store.go(Page::Budgets),
                                InsightAction::ShowCategory(id) => store.show_category(id),
                                InsightAction::RecordPayment(card) => editor.set(Some(Editor::Transfer {
                                    kind: TxKind::CardPayment,
                                    account: Some(card),
                                    goal: None,
                                })),
                                InsightAction::OpenAccounts => store.go(Page::Accounts),
                                InsightAction::OpenGoals => store.go(Page::Goals),
                                InsightAction::OpenSubscriptions => store.go(Page::Subscriptions),
                            }
                        },
                        "{text}"
                    }
                }
            }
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
                                    Ok(()) => store.notify("Category deleted. Its purchases moved to Other.", None),
                                    Err(e) => store.notify(e.to_string(), None),
                                }
                            }
                            ConfirmAction::DeleteCard(id) => {
                                store.update(|d| { let _ = d.delete_card(id); });
                                store.notify("Card removed. Its purchases still count as spending.", None);
                            }
                            ConfirmAction::DeleteSavings(id) => {
                                store.update(|d| { let _ = d.delete_savings(id); });
                                store.notify("Savings account removed.", None);
                            }
                            ConfirmAction::DeleteGoal(id) => {
                                store.update(|d| { let _ = d.delete_goal(id); });
                                store.notify("Goal removed. The money stays in savings.", None);
                            }
                            ConfirmAction::DeleteSubscription(id) => {
                                store.update(|d| { let _ = d.delete_subscription(id); });
                                store.notify("Subscription removed. Charges already recorded stay in your expenses.", None);
                            }
                            ConfirmAction::DeleteDebit(id) => {
                                store.update(|d| { let _ = d.delete_debit(id); });
                                store.notify("Debit card removed. Its transactions now count as cash.", None);
                            }
                            ConfirmAction::LoadSample => {
                                let today = (store.today)();
                                store.replace(sample_data(today));
                                let mut month = store.month;
                                month.set(YearMonth::of(today));
                                store.go(Page::Overview);
                                store.notify("Sample data loaded.", None);
                            }
                            ConfirmAction::EraseAll => {
                                store.replace(AppData::default());
                                store.notify("All data erased.", None);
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
            if let Some(tx) = undo {
                button {
                    class: "btn link on-dark",
                    onclick: move |_| {
                        let tx = tx.clone();
                        store.update(move |d| d.transactions.push(tx));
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
    let init_debit = match &existing {
        Some(t) => t.debit,
        None => {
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
    let mut error = use_signal(|| None::<String>);

    let data = store.data.read();
    let categories = data.categories.clone();
    let cards = data.cards.clone();
    let savings = data.savings.clone();
    let goals = data.goals.clone();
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
    let short_of = match (kind(), debit(), parse_amount(&amount())) {
        (k, Some(id), Ok(cents))
            if !is_edit
                && cents > 0
                && !matches!(k, TxKind::Income | TxKind::SavingsWithdrawal)
                && (k != TxKind::Expense || account().is_none()) =>
        {
            debits.iter().find(|d| d.0 == id).filter(|d| cents > d.2).map(|d| (d.1.clone(), d.2))
        }
        _ => None,
    };
    let k = kind();
    let title = match (is_edit, k) {
        (false, TxKind::Expense) => "Add expense".to_string(),
        (false, TxKind::Income) => "Add income".to_string(),
        (false, TxKind::CardPayment) => "Record card payment".to_string(),
        (false, TxKind::SavingsDeposit) => "Move money to savings".to_string(),
        (false, TxKind::SavingsWithdrawal) => "Take money from savings".to_string(),
        (true, k) => format!("Edit {}", k.label().to_lowercase()),
    };
    let save_label = if is_edit { "Save changes".to_string() } else { title.clone() };

    let mut submit = move || {
        let cents = match parse_amount(&amount()) {
            Ok(c) if c > 0 => c,
            Ok(_) => return error.set(Some("Amounts must be above zero.".into())),
            Err(e) => return error.set(Some(e.to_string())),
        };
        let Ok(d) = NaiveDate::parse_from_str(&date(), "%Y-%m-%d") else {
            return error.set(Some("Pick a date.".into()));
        };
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
                } else {
                    match kind() {
                        TxKind::Expense => format!("Expense of {} added.", cur.format(cents)),
                        TxKind::Income => format!("Income of {} added.", cur.format(cents)),
                        TxKind::CardPayment => format!("Card payment of {} recorded.", cur.format(cents)),
                        TxKind::SavingsDeposit => format!("{} moved to savings.", cur.format(cents)),
                        TxKind::SavingsWithdrawal => format!("{} taken from savings.", cur.format(cents)),
                    }
                };
                store.notify(msg, None);
            }
            Err(e) => error.set(Some(e.to_string())),
        }
    };

    let kind_option = move |value: TxKind, label: &'static str, icon: Icon| {
        let on = kind() == value;
        rsx! {
            button {
                r#type: "button",
                role: "radio",
                "aria-checked": "{on}",
                class: if on { "seg-opt on" } else { "seg-opt" },
                onclick: move |_| kind.set(value),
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
                if matches!(k, TxKind::Expense | TxKind::Income) {
                    div { class: "segmented", role: "radiogroup", "aria-label": "Type",
                        {kind_option(TxKind::Expense, "Expense", Icon::Minus)}
                        {kind_option(TxKind::Income, "Income", Icon::Plus)}
                    }
                } else if is_savings(k) {
                    div { class: "segmented", role: "radiogroup", "aria-label": "Direction",
                        {kind_option(TxKind::SavingsDeposit, "Put in", Icon::Plus)}
                        {kind_option(TxKind::SavingsWithdrawal, "Take out", Icon::Minus)}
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
                            legend { class: "field-label", "Paid with" }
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

                if k != TxKind::Expense && !debits.is_empty() {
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
                                let mut removed = None;
                                store.update(|d| removed = d.delete_transaction(id));
                                editor.set(None);
                                store.notify("Transaction deleted.", removed);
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
