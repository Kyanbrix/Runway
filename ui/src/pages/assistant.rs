//! The AI assistant: a chat about this month's money. The conversation lives
//! in the store's memory only (see `Store::ai_chat`).

use dioxus::prelude::*;
use finance_core::ai::{ReplyBlock, reply_blocks, starter_questions};
use finance_core::{ChatMessage, ChatRole};

use crate::components::icons::{Icon, Svg};
use crate::store::use_store;

/// A chat about this month with an AI model. The conversation lives in the
/// store's memory only, so it's gone when the app closes.
#[component]
pub fn Assistant() -> Element {
    let store = use_store();
    let busy = (store.ai_busy)();
    let error = (store.ai_error)();
    let messages = (store.ai_chat)();
    let mut draft = use_signal(String::new);
    let in_app = store.signed_in();
    let unanswered = messages.last().is_some_and(|m| m.role == ChatRole::User);
    // Questions picked from what needs attention this month.
    let starters = starter_questions(&store.data.read(), (store.today)());

    // Keep the newest message in view.
    let count = messages.len();
    use_effect(use_reactive!(|count, busy| {
        let _ = (count, busy);
        document::eval("const l = document.querySelector('.ai-log'); if (l) l.scrollTop = l.scrollHeight;");
    }));

    let mut send = move |text: String| {
        if text.trim().is_empty() || *store.ai_busy.peek() {
            return;
        }
        store.send_ai_message(&text);
        draft.set(String::new());
    };

    rsx! {
        div { class: "page assistant-page",
            header { class: "page-head assistant-head",
                h1 { class: "page-title", Svg { icon: Icon::Sparkle, size: 26 } "AI assistant" }
                if in_app && !messages.is_empty() {
                    button { class: "btn ghost small", onclick: move |_| store.clear_ai_chat(), "Clear chat" }
                }
            }
            p { class: "page-lede",
                if messages.is_empty() {
                    "Ask about this month's spending, bills, cards and goals. Pick a question or write your own."
                } else {
                    "Works from your figures as of the first message. Clear the chat to pick up new entries."
                }
            }
        section { class: "panel ai-panel",
            if !in_app {
                p { class: "muted", "The AI assistant works in the desktop and phone apps." }
            } else {
                if !messages.is_empty() {
                    div { class: "ai-log", role: "log", "aria-live": "polite", "aria-busy": "{busy}",
                        {messages.iter().enumerate().map(|(i, m)| rsx! { ChatBubble { key: "{i}", message: m.clone() } })}
                        if busy {
                            p { class: "ai-working", role: "status",
                                span { class: "spinner", "aria-hidden": "true" }
                                "Thinking…"
                            }
                        }
                    }
                } else {
                    div { class: "chips ai-starters",
                        for q in starters {
                            button {
                                key: "{q}",
                                class: "chip",
                                disabled: busy,
                                onclick: {
                                    let q = q.clone();
                                    move |_| send(q.clone())
                                },
                                "{q}"
                            }
                        }
                    }
                }
                if let Some(msg) = error {
                    div { class: "ai-error",
                        p { class: "form-error", role: "alert", Svg { icon: Icon::Alert, size: 16 } "{msg}" }
                        if unanswered {
                            button { class: "btn ghost small", onclick: move |_| store.retry_ai(), "Try again" }
                        }
                    }
                }
                form {
                    class: "ai-compose",
                    onsubmit: move |e| {
                        e.prevent_default();
                        send(draft());
                    },
                    textarea {
                        rows: "2",
                        "aria-label": "Message the AI assistant",
                        placeholder: "Ask about your money…",
                        value: "{draft}",
                        oninput: move |e| draft.set(e.value()),
                        onkeydown: move |e| {
                            if e.key() == Key::Enter && !e.modifiers().shift() && !e.is_composing() {
                                e.prevent_default();
                                send(draft());
                            }
                        },
                    }
                    button {
                        class: "btn primary",
                        r#type: "submit",
                        disabled: busy || draft().trim().is_empty(),
                        "Send"
                    }
                }
                p { class: "ai-note",
                    "Sends your monthly totals, card, debit, goal and subscription figures to OpenAI. Transaction notes stay on your device. The chat is erased when you close Runway."
                }
            }
        }
        }
    }
}

#[component]
fn ChatBubble(message: ChatMessage) -> Element {
    match message.role {
        ChatRole::User => rsx! {
            div { class: "ai-msg user",
                span { class: "sr-only", "You: " }
                {message.text.lines().enumerate().map(|(i, line)| rsx! {
                    if i > 0 { br {} }
                    "{line}"
                })}
            }
        },
        ChatRole::Assistant => rsx! {
            div { class: "ai-msg assistant",
                span { class: "sr-only", "Assistant: " }
                {reply_blocks(&message.text).into_iter().map(|block| match block {
                    ReplyBlock::Paragraph(lines) => rsx! {
                        p {
                            {lines.iter().enumerate().map(|(i, line)| rsx! {
                                if i > 0 { br {} }
                                "{line}"
                            })}
                        }
                    },
                    ReplyBlock::Bullets(items) => rsx! {
                        ul {
                            {items.iter().map(|item| rsx! { li { "{item}" } })}
                        }
                    },
                })}
            }
        },
    }
}
