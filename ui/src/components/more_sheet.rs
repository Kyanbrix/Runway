//! The "More" tab of the phone tab bar and the sheet it opens. The bar keeps
//! the daily pages; the rest live here. The sheet uses the dialog markup
//! (`.dialog .dialog-head .icon-btn`) so Android Back closes it.

use dioxus::prelude::*;

use super::icons::{Icon, Svg};
use crate::store::{Page, use_store};

/// Pages that leave the phone tab bar for the More sheet.
pub const MORE_PAGES: [Page; 8] = [
    Page::Savings,
    Page::Subscriptions,
    Page::Goals,
    Page::Year,
    Page::Currency,
    Page::Stocks,
    Page::Assistant,
    Page::Settings,
];

fn note(page: Page) -> &'static str {
    match page {
        Page::Subscriptions => "Recurring monthly charges",
        Page::Savings => "Your piggy banks",
        Page::Goals => "What you're saving for",
        Page::Year => "Where the year's money went",
        Page::Currency => "Convert pesos and see rates",
        Page::Stocks => "All PSE stocks and today's prices",
        Page::Assistant => "Ask about your money",
        Page::Settings => "Income, theme and data",
        _ => "",
    }
}

/// The last tab in the bar. Hidden on wide screens, where the sidebar lists
/// every page.
#[component]
pub fn MoreTab() -> Element {
    let store = use_store();
    let mut page = store.page;
    let mut open = use_signal(|| false);
    let inside = MORE_PAGES.contains(&page());

    rsx! {
        li { class: "nav-more",
            button {
                class: if inside { "nav-item on" } else { "nav-item" },
                "aria-current": if inside { "true" } else { "false" },
                "aria-haspopup": "dialog",
                "aria-expanded": if open() { "true" } else { "false" },
                onclick: move |_| open.set(true),
                Svg { icon: Icon::Grid, size: 20 }
                span { "More" }
            }
            if open() {
                div {
                    class: "scrim more-scrim",
                    onclick: move |_| open.set(false),
                    div {
                        class: "dialog more-sheet",
                        role: "dialog",
                        "aria-modal": "true",
                        "aria-label": "More pages",
                        onclick: move |e| e.stop_propagation(),
                        onkeydown: move |e| if e.key() == Key::Escape { open.set(false) },
                        header { class: "dialog-head",
                            h2 { "More" }
                            button { class: "icon-btn", "aria-label": "Close", onclick: move |_| open.set(false),
                                Svg { icon: Icon::Close, size: 20 }
                            }
                        }
                        ul { class: "more-grid",
                            {MORE_PAGES.iter().enumerate().map(|(i, p)| {
                                let p = *p;
                                let on = page() == p;
                                let focus_me = on || (!inside && i == 0);
                                rsx! {
                                    li { key: "{p.label()}",
                                        button {
                                            class: if on { "more-tile on" } else { "more-tile" },
                                            "aria-current": if on { "page" } else { "false" },
                                            onmounted: move |e| async move {
                                                if focus_me { let _ = e.set_focus(true).await; }
                                            },
                                            onclick: move |_| {
                                                page.set(p);
                                                open.set(false);
                                            },
                                            Svg { icon: crate::icon_for(p), size: 22 }
                                            span { class: "more-tile-label", "{p.label()}" }
                                            span { class: "more-tile-note", "{note(p)}" }
                                        }
                                    }
                                }
                            })}
                        }
                    }
                }
            }
        }
    }
}
