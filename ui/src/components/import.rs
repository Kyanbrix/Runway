//! Importing a bank statement: pick the file (and unlock it) or screenshots of
//! the bank's app, review what's in it, then add the ticked rows. Files are
//! read here in the web view; they and their passwords are only ever held in
//! memory, for as long as this dialog is open. Screenshots are read by the AI,
//! and only sent once the user taps the button that says so.

use dioxus::prelude::*;
use finance_core::import::{Choice, choices, review};
use finance_core::screenshots::{PER_REQUEST, Shot, combine};
use finance_core::{BalanceCheck, Found, ImportRow, PESO, Statement, YearMonth};
use statement_file::{OpenError, open};

use crate::components::icons::{Icon, Svg};
use crate::components::widgets::Modal;
use crate::bridge;
use crate::images;
use crate::store::{Page, Undo, use_store};

/// Statements are far smaller; this only stops a wrong pick from hanging the app.
const MAX_BYTES: u64 = 25 * 1024 * 1024;
const MAX_PICTURES: usize = 30;
/// Requests waiting at the same time.
const AT_ONCE: usize = 3;
const ACCEPT: &str = "image/*,.pdf,.xlsx,application/pdf,application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";

#[derive(Debug, Clone, PartialEq)]
enum Picked {
    File { name: String, bytes: Vec<u8> },
    /// Screenshots, in the order they were taken.
    Pictures(Vec<Vec<u8>>),
}

impl Picked {
    fn label(&self) -> String {
        match self {
            Picked::File { name, .. } => name.clone(),
            Picked::Pictures(p) if p.len() == 1 => "1 screenshot".into(),
            Picked::Pictures(p) => format!("{} screenshots", p.len()),
        }
    }
}

fn is_document(name: &str) -> bool {
    let name = name.to_lowercase();
    [".pdf", ".xlsx", ".xls"].iter().any(|end| name.ends_with(end))
}

/// Reads what was picked in the file chooser.
async fn load(mut files: Vec<dioxus::html::FileData>) -> Result<Picked, String> {
    if files.iter().any(|f| f.size() > MAX_BYTES) {
        return Err("That file is too large to be a statement or screenshot.".into());
    }
    let bytes = async |f: &dioxus::html::FileData| {
        f.read_bytes().await.map(|b| b.to_vec()).map_err(|_| format!("{} couldn't be opened.", f.name()))
    };
    if let [file] = files.as_slice()
        && !file.content_type().is_some_and(|t| t.starts_with("image/"))
    {
        return Ok(Picked::File { name: file.name(), bytes: bytes(file).await? });
    }
    if files.iter().any(|f| is_document(&f.name())) {
        return Err("Choose one PDF or Excel file, or only screenshots.".into());
    }
    if files.len() > MAX_PICTURES {
        return Err(format!("Choose up to {MAX_PICTURES} screenshots at a time."));
    }
    // Phones put the time in a screenshot's name.
    files.sort_by_key(|f| f.name());
    let mut pictures = Vec::with_capacity(files.len());
    for f in &files {
        pictures.push(bytes(f).await?);
    }
    Ok(Picked::Pictures(pictures))
}

#[component]
pub fn ImportDialog(on_close: EventHandler<()>) -> Element {
    let store = use_store();
    let accounts: Vec<(u64, String)> = {
        let data = store.data.read();
        let debits = data.debit_accounts.iter().map(|a| (a.id, a.name.clone()));
        debits.chain(data.cards.iter().map(|c| (c.id, c.name.clone()))).collect()
    };
    let only = if let [(id, _)] = accounts.as_slice() { Some(*id) } else { None };
    let mut account = use_signal(|| only);
    let mut picked = use_signal(|| None::<Picked>);
    // Prepared pictures, and the AI's answer for each request's worth of them:
    // trying again after a failure only sends what's missing.
    let mut parts = use_signal(Vec::<String>::new);
    let mut answers = use_signal(Vec::<Option<Vec<Shot>>>::new);
    let mut locked = use_signal(|| false);
    let mut password = use_signal(String::new);
    let mut opening = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let mut statement = use_signal(|| None::<Statement>);

    let mut pick = move |choice: Option<Picked>| {
        picked.set(choice);
        parts.set(Vec::new());
        answers.set(Vec::new());
        locked.set(false);
        password.set(String::new());
        error.set(None);
    };

    // Screenshots shared to the phone app, also while this is already open.
    use_effect(move || {
        let mut shared = store.shared_images;
        if !shared.read().is_empty() && !opening() {
            let mut pictures = shared.take();
            pictures.truncate(MAX_PICTURES);
            statement.set(None);
            pick(Some(Picked::Pictures(pictures)));
        }
    });

    // Opens the picked file, with the password once it turned out to be locked.
    let mut read_file = move || {
        if opening() {
            return;
        }
        opening.set(true);
        error.set(None);
        spawn(async move {
            // Unlocking keeps the page busy for a moment: show that first.
            gloo_timers::future::TimeoutFuture::new(40).await;
            let result = {
                let picked = picked.peek();
                let password = password.peek();
                let bytes = if let Some(Picked::File { bytes, .. }) = picked.as_ref() { bytes.as_slice() } else { &[] };
                open(bytes, locked.peek().then_some(password.as_str()))
            };
            opening.set(false);
            match result {
                Ok(s) => {
                    password.set(String::new());
                    statement.set(Some(s));
                }
                Err(OpenError::NeedsPassword) => locked.set(true),
                Err(e) => error.set(Some(e.to_string())),
            }
        });
    };

    let mut read_pictures = move || {
        if opening() {
            return;
        }
        if !bridge::in_tauri() {
            return error.set(Some("Screenshots can only be read in the Runway app, where you're signed in.".into()));
        }
        opening.set(true);
        error.set(None);
        spawn(async move {
            let result = async {
                if parts.peek().is_empty() {
                    let pictures = if let Some(Picked::Pictures(p)) = picked.peek().as_ref() { p.clone() } else { Vec::new() };
                    let mut all = Vec::new();
                    for (i, bytes) in pictures.iter().enumerate() {
                        let prepared = images::prepare(bytes).await;
                        all.extend(prepared.ok_or_else(|| format!("Screenshot {} couldn't be opened. Use PNG or JPEG pictures.", i + 1))?);
                    }
                    answers.set(vec![None; all.len().div_ceil(PER_REQUEST)]);
                    parts.set(all);
                }
                let requests: Vec<(usize, Vec<String>)> =
                    parts.peek().chunks(PER_REQUEST).map(<[String]>::to_vec).enumerate().collect();
                let missing: Vec<_> = requests.into_iter().filter(|(i, _)| answers.peek()[*i].is_none()).collect();
                for group in missing.chunks(AT_ONCE) {
                    let replies = group.iter().map(|(i, images)| async move {
                        let reply = store.read_screenshots(images.clone()).await?;
                        answers.write()[*i] = Some(reply);
                        Ok::<_, String>(())
                    });
                    for reply in futures_util::future::join_all(replies).await {
                        reply?;
                    }
                }
                let shots: Vec<Shot> = answers.peek().iter().flatten().flatten().cloned().collect();
                combine(&shots, *store.today.peek()).ok_or_else(|| {
                    "No transactions were found in these screenshots. Use ones that show your bank's transaction list.".to_string()
                })
            }
            .await;
            opening.set(false);
            match result {
                Ok(s) => statement.set(Some(s)),
                Err(e) => error.set(Some(e)),
            }
        });
    };

    if accounts.is_empty() {
        return rsx! {
            Modal { title: "Import statement", on_close,
                p { class: "dialog-text", "First add the bank account, e-wallet, credit card or pay later account the statement is from, so Runway knows where its transactions belong." }
                div { class: "dialog-actions",
                    button { class: "btn ghost", onclick: move |_| on_close.call(()), "Cancel" }
                    button { class: "btn primary", onclick: move |_| store.go(Page::Accounts), "Go to Cards" }
                }
            }
        };
    }
    if let (Some(s), Some(id)) = (statement(), account()) {
        return rsx! {
            Review {
                account: id,
                statement: s,
                on_back: move |_| {
                    statement.set(None);
                    pick(None);
                },
                on_close,
            }
        };
    }

    let label = picked.read().as_ref().map(Picked::label);
    let nothing_picked = label.is_none();
    let pictures = matches!(&*picked.read(), Some(Picked::Pictures(_)));
    let total = answers.read().len();
    let done = answers.read().iter().flatten().count();
    let button = match (opening(), pictures) {
        (true, true) if done > 0 => format!("Reading… {}%", done * 100 / total),
        (true, true) => "Reading…".to_string(),
        (true, false) => "Opening…".to_string(),
        (false, true) if done > 0 => "Try again".to_string(),
        (false, true) => "Send to AI and read".to_string(),
        (false, false) if locked() => "Unlock".to_string(),
        (false, false) => "Continue".to_string(),
    };
    rsx! {
        Modal { title: "Import statement", on_close,
            form {
                class: "tx-form",
                onsubmit: move |e| {
                    e.prevent_default();
                    if account().is_none() {
                        error.set(Some("Choose which account the statement is from.".into()));
                    } else if locked() && password.peek().is_empty() {
                        error.set(Some("Enter the file's password.".into()));
                    } else if pictures {
                        read_pictures();
                    } else {
                        read_file();
                    }
                },
                label { class: "field",
                    span { class: "field-label", "Statement from" }
                    select {
                        onchange: move |e| { account.set(e.value().parse().ok()); error.set(None); },
                        if account().is_none() {
                            option { value: "", selected: true, "Choose an account" }
                        }
                        for (id, name) in accounts {
                            option { key: "{id}", value: "{id}", selected: account() == Some(id), "{name}" }
                        }
                    }
                }
                div { class: "field",
                    span { class: "field-label", "File or screenshots" }
                    label { class: "file-pick",
                        input {
                            r#type: "file",
                            class: "sr-only",
                            accept: ACCEPT,
                            multiple: true,
                            disabled: opening(),
                            "aria-label": "Choose a PDF, an Excel file or screenshots",
                            onchange: move |e| async move {
                                let files = e.files();
                                if files.is_empty() {
                                    return;
                                }
                                pick(None);
                                match load(files).await {
                                    Ok(choice) => {
                                        let is_file = matches!(choice, Picked::File { .. });
                                        pick(Some(choice));
                                        // Finds out right away whether it needs a password.
                                        if is_file && account.peek().is_some() {
                                            read_file();
                                        }
                                    }
                                    Err(e) => error.set(Some(e)),
                                }
                            },
                        }
                        Svg { icon: Icon::Import, size: 18 }
                        span { class: "file-name", {label.unwrap_or_else(|| "Choose a PDF, Excel (.xlsx) or screenshots".into())} }
                    }
                }
                if locked() {
                    label { class: "field",
                        span { class: "field-label", "File password" }
                        input {
                            r#type: "password",
                            autocomplete: "off",
                            value: "{password}",
                            onmounted: move |e| async move { let _ = e.set_focus(true).await; },
                            oninput: move |e| { password.set(e.value()); error.set(None); },
                        }
                        span { class: "field-hint", "This file is locked. Your bank's email or app says what the password is." }
                    }
                }
                if pictures {
                    p { class: "field-hint",
                        "Screenshots are sent to OpenAI, through Runway's server, to be read. Runway doesn't keep them. Overlapping ones are fine: repeated rows are added once."
                    }
                } else {
                    p { class: "field-hint",
                        "PDF and Excel files are read on this device: they aren't uploaded, and the password isn't saved. No file from your bank? Choose screenshots of its transaction list."
                    }
                }
                if let Some(msg) = error() {
                    p { class: "form-error", role: "alert", Svg { icon: Icon::Alert, size: 16 } "{msg}" }
                }
                div { class: "dialog-actions",
                    button { r#type: "button", class: "btn ghost", onclick: move |_| on_close.call(()), "Cancel" }
                    button { r#type: "submit", class: "btn primary", disabled: nothing_picked || opening(), "{button}"
                    }
                }
            }
        }
    }
}

/// "Nov 1 – Nov 30, 2026"
fn date_range(rows: &[ImportRow]) -> String {
    let (Some(newest), Some(oldest)) = (rows.first(), rows.last()) else { return String::new() };
    let start = if YearMonth::of(oldest.date).year == YearMonth::of(newest.date).year { "%b %-d" } else { "%b %-d, %Y" };
    format!("{} – {}", oldest.date.format(start), newest.date.format("%b %-d, %Y"))
}

#[component]
fn Review(account: u64, statement: Statement, on_back: EventHandler<()>, on_close: EventHandler<()>) -> Element {
    let store = use_store();
    let mut rows = use_signal(|| review(&store.data.peek(), account, &statement));
    let mut error = use_signal(|| None::<String>);

    let data = store.data.read();
    let name = data
        .debit_account(account)
        .map(|a| a.name.clone())
        .or_else(|| data.card(account).map(|c| c.name.clone()))
        .unwrap_or_default();
    let money_out = choices(&data, account, false);
    let money_in = choices(&data, account, true);
    drop(data);
    let list = rows();
    let ticked = list.iter().filter(|r| r.include).count();
    let salaries = list.iter().filter(|r| r.confirms_salary()).count();
    let skipped = list.len() - ticked - salaries;
    // Runway can't tell new money from the user's own savings or a loan.
    let maybe_savings = list.iter().any(|r| r.include && r.choice == Choice::Income)
        && money_in.iter().any(|(c, _)| matches!(c, Choice::Savings(_) | Choice::Loan(_)));
    let action = match ticked {
        0 if salaries > 0 => "Mark salary as arrived".to_string(),
        0 => "Nothing to import".to_string(),
        1 => "Import 1 transaction".to_string(),
        n => format!("Import {n} transactions"),
    };

    let import = move |_| {
        let mut result = Ok(Vec::new());
        store.update(|d| result = d.import_rows(account, &rows.peek()));
        match result {
            Ok(ids) => {
                // Show the newest month something was added to.
                if let Some(newest) = rows.peek().iter().find(|r| r.include) {
                    let mut month = store.month;
                    month.set(YearMonth::of(newest.date));
                }
                let count = ids.len() - salaries;
                let message = if count == 0 { "Salary marked as arrived.".to_string() } else if count == 1 { "1 transaction imported.".to_string() } else { format!("{count} transactions imported.") };
                store.notify_undo(message, Undo::Import(ids));
                on_close.call(());
            }
            Err(e) => error.set(Some(e.to_string())),
        }
    };

    rsx! {
        Modal { title: "Review statement", on_close, wide: true,
            p { class: "dialog-text import-summary", "{name}, {date_range(&list)}. {list.len()} found." }
            match statement.check {
                BalanceCheck::Matches => rsx! {
                    p { class: "import-check", Svg { icon: Icon::Check, size: 16 } "Every row adds up with the statement's running balance." }
                },
                BalanceCheck::Off(_) => rsx! {
                    div { class: "inline-alert warning", role: "alert",
                        Svg { icon: Icon::Alert, size: 16 }
                        span { "Some rows don't add up with the statement's running balance, so one may be missing or misread. Compare them with the file before importing." }
                    }
                },
                BalanceCheck::NoBalance if statement.from_screenshots => rsx! {
                    p { class: "field-hint", "The AI read these from your screenshots and can make mistakes, so compare them before importing." }
                },
                BalanceCheck::NoBalance => rsx! {
                    p { class: "field-hint", "This statement has no running balance to check against, so look the amounts over." }
                },
            }
            if statement.repeats > 0 {
                p { class: "field-hint",
                    if statement.repeats == 1 { "1 row seen on two screenshots is listed once." } else { "{statement.repeats} rows seen on more than one screenshot are listed once." }
                }
            }
            if statement.unread > 0 {
                div { class: "inline-alert warning", role: "alert",
                    Svg { icon: Icon::Alert, size: 16 }
                    span {
                        if statement.unread == 1 { "1 row isn't listed" } else { "{statement.unread} rows aren't listed" }
                        if statement.from_screenshots {
                            ": too blurry, or their date was out of view. Add them by hand, or take a screenshot that shows the date."
                        } else {
                            ": their amount couldn't be read. Add them by hand."
                        }
                    }
                }
            }
            if maybe_savings {
                p { class: "field-hint", "Money from your own savings or a loan isn't income. For those rows, change \"Income\" to \"From savings\" or \"Borrowed\"." }
            }
            ul { class: "import-list",
                for (i, row) in list.into_iter().enumerate() {
                    li { key: "{i}", class: if row.include { "import-row" } else { "import-row off" },
                        label { class: "import-main",
                            input {
                                r#type: "checkbox",
                                checked: row.include,
                                onchange: move |e| rows.write()[i].include = e.checked(),
                            }
                            span { class: "import-text",
                                span { class: "import-title", "{row.description}" }
                                span { class: "tx-meta",
                                    {row.date.format("%b %-d").to_string()}
                                    if row.date_guessed { ", date not shown: please check" }
                                }
                            }
                            span { class: if row.money_in { "tx-amount income" } else { "tx-amount spent" },
                                if row.money_in { "+" } else { "−" }
                                {PESO.format(row.amount)}
                            }
                        }
                        div { class: "import-as",
                            if let Some(reason) = reason(&row) {
                                span { class: "tag", "{reason}" }
                            } else if row.to_self {
                                span { class: "field-hint", "Sent to yourself, so it isn't spending" }
                            }
                            if row.include {
                                select {
                                    "aria-label": "Record {row.description} as",
                                    onchange: {
                                        let options = if row.money_in { money_in.clone() } else { money_out.clone() };
                                        move |e: FormEvent| {
                                            if let Some((c, _)) = e.value().parse::<usize>().ok().and_then(|n| options.get(n)) {
                                                rows.write()[i].choice = *c;
                                            }
                                        }
                                    },
                                    for (n, (choice, label)) in (if row.money_in { &money_in } else { &money_out }).iter().enumerate() {
                                        option { key: "{n}", value: "{n}", selected: *choice == row.choice, "{label}" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if let Some(msg) = error() {
                p { class: "form-error", role: "alert", Svg { icon: Icon::Alert, size: 16 } "{msg}" }
            }
            div { class: "dialog-actions import-actions",
                if skipped > 0 {
                    span { class: "field-hint push-left", "{skipped} left out" }
                }
                button { class: "btn ghost", onclick: move |_| on_back.call(()), "Back" }
                button { class: "btn primary", disabled: ticked + salaries == 0, onclick: import, "{action}" }
            }
        }
    }
}

/// Why a row starts unticked.
fn reason(row: &ImportRow) -> Option<String> {
    match &row.found {
        Found::New => None,
        Found::Imported => Some("Already imported".into()),
        Found::Similar { name, date } => Some(format!("Already in Runway: {name}, {}", date.format("%b %-d"))),
        Found::Salary if row.confirms_salary() => Some("Your salary: will be marked as arrived".into()),
        Found::Salary => Some("Looks like your salary, already counted".into()),
    }
}
