use dioxus::prelude::*;
use finance_core::{PESO, ThemePref, cents_to_input, parse_amount};

use crate::bridge;
use crate::components::icons::{Icon, Svg};
use crate::store::{ConfirmAction, use_store};

#[component]
pub fn Settings() -> Element {
    let store = use_store();
    let settings = store.data.read().settings.clone();
    let mut salary = use_signal(|| {
        if settings.salary > 0 {
            cents_to_input(settings.salary)
        } else {
            String::new()
        }
    });
    let mut salary_error = use_signal(|| None::<String>);
    let location = use_resource(|| async { bridge::data_location().await });
    let cur = PESO;
    let goal = settings.savings_goal_pct;
    let goal_amount = cur.format_whole(settings.salary * goal as i64 / 100);

    let mut save_salary = move || match parse_amount(&salary()) {
        Ok(v) => {
            salary_error.set(None);
            if v != store.data.peek().settings.salary {
                store.update(|d| d.settings.salary = v);
                store.notify("Take-home pay updated.", None);
            }
        }
        Err(e) => salary_error.set(Some(e.to_string())),
    };

    rsx! {
        div { class: "page narrow",
            h1 { class: "page-title", "Settings" }

            section { class: "panel settings-group",
                h2 { class: "panel-title", "Income and goals" }
                label { class: "field",
                    span { class: "field-label", "Monthly take-home pay" }
                    div { class: "amount-input compact",
                        span { class: "currency-symbol", "{cur.symbol}" }
                        input {
                            r#type: "text",
                            inputmode: "decimal",
                            placeholder: "0.00",
                            value: "{salary}",
                            "aria-invalid": "{salary_error().is_some()}",
                            oninput: move |e| salary.set(e.value()),
                            onblur: move |_| save_salary(),
                            onkeydown: move |e| if e.key() == Key::Enter { save_salary() },
                        }
                    }
                    span { class: "field-hint", "What lands in your account after tax. Extra income can be added as transactions." }
                    if let Some(msg) = salary_error() {
                        span { class: "form-error", role: "alert", "{msg}" }
                    }
                }
                label { class: "field",
                    span { class: "field-label", "Savings goal: {goal}% of income ({goal_amount} a month)" }
                    input {
                        r#type: "range",
                        min: "0",
                        max: "60",
                        step: "5",
                        value: "{goal}",
                        oninput: move |e| {
                            if let Ok(v) = e.value().parse::<u8>() {
                                store.update(|d| d.settings.savings_goal_pct = v);
                            }
                        },
                    }
                    span { class: "field-hint", "20% is a common starting point. Your daily allowance is what's left after this is set aside." }
                }
            }

            section { class: "panel settings-group",
                h2 { class: "panel-title", "Appearance" }
                div { class: "segmented", role: "radiogroup", "aria-label": "Theme",
                    {[(ThemePref::System, "Match system", Icon::Monitor), (ThemePref::Light, "Light", Icon::Sun), (ThemePref::Dark, "Dark", Icon::Moon)]
                        .into_iter()
                        .map(|(pref, label, icon)| {
                            let on = settings.theme == pref;
                            rsx! {
                                button {
                                    key: "{label}",
                                    role: "radio",
                                    "aria-checked": "{on}",
                                    class: if on { "seg-opt on" } else { "seg-opt" },
                                    onclick: move |_| store.update(|d| d.settings.theme = pref),
                                    Svg { icon, size: 16 }
                                    "{label}"
                                }
                            }
                        })}
                }
            }

            SyncSection {}
            AiKeySection {}

            section { class: "panel settings-group",
                h2 { class: "panel-title", "Your data" }
                p { class: "muted",
                    "Everything is saved on this device. With sync on, an encrypted copy also goes to your own database. Only AI reviews send figures to OpenAI, and only when you ask for one."
                }
                p { class: "data-path",
                    match &*location.read() {
                        Some(path) => rsx! { code { "{path}" } },
                        None => rsx! { "Finding data folder" },
                    }
                }
                div { class: "button-row",
                    button {
                        class: "btn ghost",
                        onclick: move |_| store.ask(
                            "Replace your data with sample data?",
                            "This swaps everything you've entered for four months of example spending. Use it to explore the app.",
                            "Load sample data",
                            ConfirmAction::LoadSample,
                        ),
                        "Load sample data"
                    }
                    button {
                        class: "btn ghost danger-text",
                        onclick: move |_| store.ask(
                            "Erase all data?",
                            "Every transaction, budget and setting will be deleted. This can't be undone.",
                            "Erase everything",
                            ConfirmAction::EraseAll,
                        ),
                        Svg { icon: Icon::Trash, size: 16 }
                        "Erase all data"
                    }
                }
            }
        }
    }
}

/// Sync details waiting for "use theirs or combine" because both sides have data.
#[derive(Clone, PartialEq)]
struct PendingLink {
    url: String,
    passphrase: String,
}

#[component]
fn SyncSection() -> Element {
    let store = use_store();
    let status = (store.sync)();
    let mut url = use_signal(String::new);
    let mut passphrase = use_signal(String::new);
    let mut repeat = use_signal(String::new);
    let mut error = use_signal(|| None::<String>);
    let mut pending = use_signal(|| None::<PendingLink>);
    let mut working = use_signal(|| false);
    let sync_error = (store.sync_error)();

    // Turns sync on. `use_shared`: start from the synced data instead of this device's.
    let enable = move |link: PendingLink, use_shared: bool| {
        spawn(async move {
            working.set(true);
            let result = async {
                bridge::sync_enable(&link.url, &link.passphrase).await?;
                let mut sync = store.sync;
                sync.set(bridge::sync_status().await);
                if use_shared {
                    let shared = bridge::sync_read().await?;
                    let data = shared
                        .data
                        .as_deref()
                        .and_then(|t| serde_json::from_str::<finance_core::AppData>(t).ok())
                        .ok_or_else(|| "The synced data couldn't be read.".to_string())?;
                    store.replace(data.normalize());
                } else {
                    store.sync_now();
                }
                Ok::<_, String>(())
            }
            .await;
            match result {
                Ok(()) => {
                    pending.set(None);
                    passphrase.set(String::new());
                    repeat.set(String::new());
                    url.set(String::new());
                    store.notify("Sync is on. Turn it on with the same details on your other device.", None);
                }
                Err(e) => {
                    pending.set(None);
                    error.set(Some(e));
                }
            }
            working.set(false);
        });
    };

    let start = move |e: FormEvent| {
        e.prevent_default();
        error.set(None);
        let link = PendingLink { url: url().trim().to_string(), passphrase: passphrase() };
        if link.url.is_empty() {
            return error.set(Some("Paste the connection string from Neon.".into()));
        }
        if link.passphrase != repeat() {
            return error.set(Some("The two passphrases don't match.".into()));
        }
        spawn(async move {
            working.set(true);
            let check = bridge::sync_check(&link.url, &link.passphrase).await;
            working.set(false);
            match check {
                Err(e) => error.set(Some(e)),
                Ok(check) => {
                    let d = store.data.peek();
                    let has_own = !d.transactions.is_empty() || !d.cards.is_empty() || !d.debit_accounts.is_empty();
                    drop(d);
                    match (check.has_data, has_own) {
                        (true, true) => pending.set(Some(link)),
                        (true, false) => enable(link, true),
                        (false, _) => enable(link, false),
                    }
                }
            }
        });
    };

    let turn_off = move |_| {
        spawn(async move {
            match bridge::sync_disable().await {
                Ok(()) => {
                    let mut sync = store.sync;
                    sync.set(bridge::sync_status().await);
                    let mut e = store.sync_error;
                    e.set(None);
                    store.notify("Sync is off on this device. The synced copy stays in your database.", None);
                }
                Err(e) => error.set(Some(e)),
            }
        });
    };

    rsx! {
        section { class: "panel settings-group",
            h2 { class: "panel-title", "Sync between devices" }
            match status.clone() {
                None => rsx! {
                    p { class: "muted", "Sync works in the desktop and phone apps." }
                },
                Some(bridge::SyncStatus { on: true, host }) => rsx! {
                    p { class: "muted",
                        "On. Runway keeps an encrypted copy in your database"
                        if let Some(host) = host { " at " code { "{host}" } }
                        " and merges changes from each device, even ones made offline. It checks for changes whenever you open the app."
                    }
                    if let Some(msg) = sync_error {
                        p { class: "form-error", role: "alert", Svg { icon: Icon::Alert, size: 16 } "Couldn't sync: {msg} Your changes are saved on this device." }
                    }
                    div { class: "button-row",
                        button { class: "btn ghost", onclick: move |_| store.sync_now(), "Sync now" }
                        button { class: "btn ghost danger-text", onclick: turn_off, "Turn off sync" }
                    }
                },
                Some(_) => rsx! {
                    p { class: "muted",
                        "Keep the same data on your phone and computer. Runway stores an encrypted copy in your own Neon database, and only your passphrase can unlock it, so Neon never sees your finances."
                    }
                    if let Some(link) = pending() {
                        div { class: "sync-choice", role: "group", "aria-label": "Database already has data",
                            p { strong { "Your database already has Runway data from another device." } " This device has data too. What should Runway do?" }
                            div { class: "button-row",
                                button { class: "btn primary", disabled: working(), onclick: {
                                    let link = link.clone();
                                    move |_| enable(link.clone(), false)
                                }, "Combine both" }
                                button { class: "btn ghost", disabled: working(), onclick: {
                                    let link = link.clone();
                                    move |_| enable(link.clone(), true)
                                }, "Use only the synced data" }
                                button { class: "btn ghost", onclick: move |_| pending.set(None), "Cancel" }
                            }
                            p { class: "field-hint", "Combine keeps everything from both. Using only the synced data replaces what's on this device." }
                        }
                    } else {
                        form { class: "sync-form", onsubmit: start,
                            label { class: "field",
                                span { class: "field-label", "Neon connection string" }
                                input {
                                    r#type: "password",
                                    autocomplete: "off",
                                    spellcheck: "false",
                                    placeholder: "postgresql://…",
                                    value: "{url}",
                                    oninput: move |e| { url.set(e.value()); error.set(None); },
                                }
                                span { class: "field-hint", "In your Neon project, choose Connect and copy the connection string." }
                            }
                            label { class: "field",
                                span { class: "field-label", "Passphrase" }
                                input {
                                    r#type: "password",
                                    autocomplete: "new-password",
                                    value: "{passphrase}",
                                    oninput: move |e| { passphrase.set(e.value()); error.set(None); },
                                }
                                span { class: "field-hint", "At least 8 characters. Use the same one on every device. If it's forgotten, the synced copy can't be opened, but each device keeps its own data." }
                            }
                            label { class: "field",
                                span { class: "field-label", "Repeat passphrase" }
                                input {
                                    r#type: "password",
                                    autocomplete: "new-password",
                                    value: "{repeat}",
                                    oninput: move |e| { repeat.set(e.value()); error.set(None); },
                                }
                            }
                            if let Some(msg) = error() {
                                p { class: "form-error", role: "alert", Svg { icon: Icon::Alert, size: 16 } "{msg}" }
                            }
                            div { class: "button-row",
                                button {
                                    r#type: "submit",
                                    class: "btn primary",
                                    disabled: working() || url().trim().is_empty() || passphrase().is_empty(),
                                    if working() { "Connecting…" } else { "Turn on sync" }
                                }
                            }
                        }
                    }
                },
            }
        }
    }
}

#[component]
fn AiKeySection() -> Element {
    let store = use_store();
    let mut status = store.ai_status;
    use_hook(move || {
        spawn(async move {
            if status.peek().is_none() {
                status.set(bridge::ai_status().await);
            }
        })
    });
    let mut key = use_signal(String::new);
    let mut error = use_signal(|| None::<String>);
    let save = move |remove: bool| {
        spawn(async move {
            let value = if remove { String::new() } else { key() };
            match bridge::set_ai_key(&value).await {
                Ok(()) => {
                    key.set(String::new());
                    error.set(None);
                    status.set(bridge::ai_status().await);
                    store.notify(if remove { "AI key removed from this device." } else { "AI key saved on this device." }, None);
                }
                Err(e) => error.set(Some(e)),
            }
        });
    };
    let current = status();
    rsx! {
        section { class: "panel settings-group",
            h2 { class: "panel-title", "AI review" }
            match current {
                None => rsx! { p { class: "muted", "AI review works in the desktop and phone apps." } },
                Some(s) => rsx! {
                    p { class: "muted",
                        if s.configured {
                            "On, using {s.model}. Ask for a review on the Suggestions page."
                        } else {
                            "Paste an OpenAI API key to get AI reviews on the Suggestions page. It's stored only on this device and isn't synced."
                        }
                    }
                    form {
                        class: "key-row",
                        onsubmit: move |e| { e.prevent_default(); save(false); },
                        label { class: "field grow",
                            span { class: "field-label", if s.configured { "Replace API key" } else { "OpenAI API key" } }
                            input {
                                r#type: "password",
                                autocomplete: "off",
                                spellcheck: "false",
                                placeholder: "sk-...",
                                value: "{key}",
                                oninput: move |e| { key.set(e.value()); error.set(None); },
                            }
                        }
                        button { r#type: "submit", class: "btn primary", disabled: key().trim().is_empty(), "Save key" }
                        if s.configured {
                            button { r#type: "button", class: "btn ghost danger-text", onclick: move |_| save(true), "Remove" }
                        }
                    }
                    if let Some(msg) = error() {
                        p { class: "form-error", role: "alert", Svg { icon: Icon::Alert, size: 16 } "{msg}" }
                    }
                },
            }
        }
    }
}
