//! Runway UI: a Dioxus app compiled to WebAssembly and hosted by Tauri.

mod bridge;
mod components;
mod fx_client;
mod images;
mod pages;
mod store;

use dioxus::core::spawn_forever;
use dioxus::prelude::*;
use finance_core::ThemePref;

use components::icons::{Icon, Svg};
use components::more_sheet::{MORE_PAGES, MoreTab};
use components::pull::{PullBadge, use_pull};
use components::widgets::{ConfirmDialog, ToastHost, TxEditor};
use store::{Editor, LoadState, Page, Store, use_store};

const STYLES: Asset = asset!("/assets/main.css");
const FONT: Asset = asset!("/assets/fonts/SchibstedGrotesk.ttf");
const FAVICON: Asset = asset!("/assets/favicon.svg");

fn main() {
    dioxus::launch(App);
}

#[component]
fn App() -> Element {
    let store = use_context_provider(Store::new);

    // Load saved data once.
    use_hook(move || {
        let mut data = store.data;
        let mut load = store.load;
        spawn(async move {
            match bridge::load().await {
                Ok(Some(saved)) => data.set(saved),
                Ok(None) => {}
                Err(e) => return load.set(LoadState::Failed(e)),
            }
            // Know who is signed in before showing anything (no network needed).
            let mut auth = store.auth;
            auth.set(bridge::auth_status().await);
            let mut available = store.reminders_available;
            available.set(bridge::reminders_available().await);
            load.set(LoadState::Ready);
            // Pick up what other devices changed since last time.
            if store.signed_in() {
                store.sync_now();
            }
        });
    });

    // While sync is on, pick up the other device's changes whenever the app
    // comes back into view, and every 10 minutes while it stays in view. Not
    // more often: the database sleeps when idle, which keeps it free.
    use_hook(move || {
        spawn(async move {
            const TICK_MS: u32 = 2_000;
            const EVERY_TICKS: u32 = 10 * 60 * 1_000 / TICK_MS;
            let mut was_active = true;
            let mut ticks = 0;
            loop {
                gloo_timers::future::TimeoutFuture::new(TICK_MS).await;
                let active = bridge::page_active();
                ticks += 1;
                let due = (active && !was_active) || (active && ticks >= EVERY_TICKS);
                was_active = active;
                if due && store.signed_in() && *store.load.peek() == LoadState::Ready {
                    ticks = 0;
                    store.sync_now();
                }
            }
        });
    });

    // Android: the browser comes back through the app's sign-in link.
    use_hook(move || {
        bridge::on_auth_callback(move |url| {
            spawn_forever(async move {
                match bridge::auth_oauth_finish(&url).await {
                    Ok(result) => store.after_sign_in(result),
                    Err(e) => {
                        let (mut waiting, mut error) = (store.auth_waiting, store.auth_error);
                        waiting.set(false);
                        error.set(Some(e));
                    }
                }
            });
        });
    });

    // A tapped subscription reminder opens Subscriptions.
    use_hook(move || {
        bridge::on_open_page(move |page| {
            if page == "subscriptions" {
                store.go(Page::Subscriptions);
            }
        });
    });

    // Screenshots shared to the phone app open the import dialog.
    use_hook(move || {
        bridge::on_shared_images(move |images| {
            if images.is_empty() {
                store.notify("Those pictures couldn't be opened.");
                return;
            }
            let mut editor = store.editor;
            let mut shared = store.shared_images;
            editor.set(None);
            shared.set(images);
            store.go(Page::Transactions);
        });
    });

    // Phone reminders follow the subscriptions: on open, after every change,
    // and when the date changes.
    use_effect(move || {
        let _ = (store.today)();
        let _ = store.data.read();
        if (store.load)() == LoadState::Ready && (store.reminders_available)() {
            store.reschedule_reminders();
        }
    });

    // Keep "today" right if the app stays open past midnight.
    use_hook(move || {
        let mut today = store.today;
        spawn(async move {
            loop {
                gloo_timers::future::TimeoutFuture::new(60_000).await;
                let now = bridge::today();
                if *today.peek() != now {
                    today.set(now);
                }
            }
        });
    });

    // Record subscription charges whose billing day has come: on open, and
    // again whenever the date changes while the app stays open.
    use_effect(move || {
        let today = (store.today)();
        if (store.load)() != LoadState::Ready {
            return;
        }
        let (subs_due, portions_due) = {
            let data = store.data.peek();
            (!data.due_subscription_charges(today).is_empty(), data.has_due_portions(today))
        };
        if !subs_due && !portions_due {
            return;
        }
        let (mut charged, mut billed) = (Vec::new(), Vec::new());
        store.update(|d| {
            charged = d.sync_subscriptions(today);
            billed = d.sync_installments(today);
        });
        if !charged.is_empty() {
            store.notify(subscription_message(&charged));
        }
        if !billed.is_empty() {
            store.notify(components::installments::installment_message(&billed));
        }
    });

    // From now on the salary only counts once the user says it arrived. Also
    // right after a salary account is added or synced in.
    use_effect(move || {
        let today = (store.today)();
        if (store.load)() == LoadState::Ready && store.data.read().counts_salary_by_date() {
            store.update(|d| d.ask_for_salaries(today));
        }
    });

    // A new page starts at its top, not wherever the last one was scrolled to.
    use_effect(move || {
        let _ = (store.page)();
        bridge::scroll_to_top();
    });

    // Apply the theme to <html> so the whole window follows it.
    use_effect(move || {
        let dark = match store.data.read().settings.theme {
            ThemePref::System => bridge::prefers_dark(),
            ThemePref::Light => false,
            ThemePref::Dark => true,
        };
        bridge::apply_theme(dark);
    });

    let font_face = format!(
        "@font-face {{ font-family: 'Schibsted Grotesk'; src: url('{FONT}') format('truetype'); font-weight: 400 900; font-display: swap; }}"
    );

    rsx! {
        document::Title { "Runway" }
        document::Link { rel: "icon", href: FAVICON }
        document::Stylesheet { href: STYLES }
        style { "{font_face}" }
        match (store.load)() {
            LoadState::Loading => rsx! { div { class: "splash", p { class: "wordmark", "Runway" } } },
            LoadState::Failed(msg) => rsx! { LoadError { msg } },
            LoadState::Ready => {
                if (store.auth)().is_some_and(|a| !a.signed_in) {
                    rsx! { pages::sign_in::SignIn {} }
                } else if (store.pending_choice)().is_some() {
                    rsx! { pages::sign_in::FirstSyncChoice {} }
                } else if store.data.read().settings.onboarded {
                    rsx! { Shell {} }
                } else {
                    rsx! { pages::onboarding::Onboarding {} ToastHost {} }
                }
            }
        }
    }
}

/// "Added Netflix to your expenses." / "Added 3 subscription charges: Netflix, Spotify…"
pub fn subscription_message(charged: &[String]) -> String {
    let mut names: Vec<&str> = Vec::new();
    for n in charged {
        if !names.contains(&n.as_str()) {
            names.push(n);
        }
    }
    match charged.len() {
        1 => format!("Added the {} charge to your expenses.", charged[0]),
        n => format!("Added {n} subscription charges to your expenses: {}.", names.join(", ")),
    }
}

#[component]
fn LoadError(msg: String) -> Element {
    rsx! {
        main { class: "onboarding",
            div { class: "onboarding-card",
                p { class: "wordmark", "Runway" }
                h1 { "Your data couldn't be opened" }
                p { class: "lede", "{msg}" }
                p { class: "muted",
                    "Nothing has been changed or deleted. Close Runway and check that the data file is readable, then open it again."
                }
            }
        }
    }
}

fn icon_for(page: Page) -> Icon {
    match page {
        Page::Overview => Icon::Overview,
        Page::Transactions => Icon::List,
        Page::Budgets => Icon::Target,
        Page::Subscriptions => Icon::Repeat,
        Page::Accounts => Icon::Card,
        Page::Savings => Icon::PiggyBank,
        Page::Goals => Icon::Flag,
        Page::Year => Icon::Pie,
        Page::Currency => Icon::Exchange,
        Page::Stocks => Icon::Trend,
        Page::Assistant => Icon::Sparkle,
        Page::Settings => Icon::Settings,
    }
}

#[component]
fn Shell() -> Element {
    let store = use_store();
    let mut page = store.page;
    let mut editor = store.editor;
    let mut save_error = store.save_error;
    let dark = store.data.read().settings.theme;
    let mut pull = use_pull();

    rsx! {
        div {
            class: "shell",
            onkeydown: move |e| {
                let m = e.modifiers();
                if (m.ctrl() || m.meta()) && e.key() == Key::Character("n".into()) {
                    e.prevent_default();
                    editor.set(Some(Editor::New(finance_core::TxKind::Expense)));
                }
            },
            a { class: "skip-link", href: "#content", "Skip to content" }
            nav { class: "sidebar", "aria-label": "Main",
                p { class: "wordmark", "Runway" }
                ul {
                    {Page::ALL.iter().map(|p| {
                        let p = *p;
                        let on = page() == p;
                        rsx! {
                            li { key: "{p.label()}", class: if MORE_PAGES.contains(&p) { "nav-overflow" },
                                button {
                                    class: if on { "nav-item on" } else { "nav-item" },
                                    "aria-current": if on { "page" } else { "false" },
                                    onclick: move |_| page.set(p),
                                    Svg { icon: icon_for(p), size: 20 }
                                    span { class: "nav-long", "{p.label()}" }
                                    span { class: "nav-short", "{p.short_label()}" }
                                }
                            }
                        }
                    })}
                    MoreTab {}
                }
                div { class: "sidebar-foot",
                    button {
                        class: "nav-item",
                        title: "Switch theme",
                        onclick: move |_| {
                            let next = match dark {
                                ThemePref::System => if bridge::prefers_dark() { ThemePref::Light } else { ThemePref::Dark },
                                ThemePref::Light => ThemePref::Dark,
                                ThemePref::Dark => ThemePref::Light,
                            };
                            store.update(|d| d.settings.theme = next);
                        },
                        Svg { icon: if matches!(dark, ThemePref::Dark) || (dark == ThemePref::System && bridge::prefers_dark()) { Icon::Sun } else { Icon::Moon }, size: 20 }
                        span { if matches!(dark, ThemePref::Dark) || (dark == ThemePref::System && bridge::prefers_dark()) { "Light theme" } else { "Dark theme" } }
                    }
                }
            }
            main { id: "content", class: "content", tabindex: "-1",
                ontouchstart: move |e| pull.down(&e),
                ontouchmove: move |e| pull.moved(&e),
                ontouchend: move |_| if pull.up() { store.refresh() },
                ontouchcancel: move |_| pull.cancel(),
                PullBadge { pull }
                if let Some(err) = save_error() {
                    div { class: "inline-alert critical", role: "alert",
                        Svg { icon: Icon::AlertOctagon, size: 16 }
                        span { "Your last change wasn't saved: {err}" }
                        button { class: "btn link", onclick: move |_| save_error.set(None), "Dismiss" }
                    }
                }
                match page() {
                    Page::Overview => rsx! { pages::overview::Overview {} },
                    Page::Transactions => rsx! { pages::transactions::Transactions {} },
                    Page::Budgets => rsx! { pages::budgets::Budgets {} },
                    Page::Subscriptions => rsx! { pages::subscriptions::Subscriptions {} },
                    Page::Accounts => rsx! { pages::accounts::Accounts {} },
                    Page::Savings => rsx! { pages::savings::Savings {} },
                    Page::Goals => rsx! { pages::goals::Goals {} },
                    Page::Year => rsx! { pages::year::Year {} },
                    Page::Currency => rsx! { pages::currency::Currency {} },
                    Page::Stocks => rsx! { pages::stocks::Stocks {} },
                    Page::Assistant => rsx! { pages::assistant::Assistant {} },
                    Page::Settings => rsx! { pages::settings::Settings {} },
                }
            }
            TxEditor {}
            ConfirmDialog {}
            ToastHost {}
        }
    }
}
