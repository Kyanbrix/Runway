//! Signing in: Google, Facebook, Discord, or email and password (with
//! account creation and password reset by emailed link). Shown before
//! anything else until someone is signed in.

use dioxus::prelude::*;

use crate::bridge;
use crate::components::icons::{Icon, Svg};
use crate::store::use_store;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    SignIn,
    /// The account is confirmed by a link in Supabase's email (its template
    /// can't be changed without a custom mail server), then the user signs in.
    Create,
    /// New password first; the emailed link brings the user back to finish.
    Reset,
}

const GOOGLE_LOGO: Asset = asset!("/assets/logos/google.png");
const FACEBOOK_LOGO: Asset = asset!("/assets/logos/facebook.png");
const DISCORD_LOGO: Asset = asset!("/assets/logos/discord.png");

const PROVIDERS: [(&str, &str, Asset); 3] = [
    ("google", "Google", GOOGLE_LOGO),
    ("facebook", "Facebook", FACEBOOK_LOGO),
    ("discord", "Discord", DISCORD_LOGO),
];

#[component]
pub fn SignIn() -> Element {
    let store = use_store();
    let mut mode = use_signal(|| Mode::SignIn);
    let mut name = use_signal(String::new);
    let mut email = use_signal(String::new);
    let mut password = use_signal(String::new);
    let mut repeat = use_signal(String::new);
    let mut waiting_text = use_signal(String::new);
    let mut info = use_signal(|| None::<String>);
    let mut working = use_signal(|| false);
    let mut error = store.auth_error;
    let mut waiting = store.auth_waiting;

    let mut switch = move |to: Mode| {
        mode.set(to);
        error.set(None);
        info.set(None);
        password.set(String::new());
        repeat.set(String::new());
    };

    let oauth = move |provider: &'static str| {
        spawn(async move {
            error.set(None);
            waiting_text.set("Finish signing in in your browser…".into());
            waiting.set(true);
            match bridge::auth_oauth(provider).await {
                Ok(Some(result)) => store.after_sign_in(result),
                // Android: the app link finishes it (see `main.rs`).
                Ok(None) => {}
                Err(e) => {
                    waiting.set(false);
                    error.set(Some(e));
                }
            }
        });
    };

    let cancel = move |_| {
        waiting.set(false);
        spawn(async move { bridge::auth_oauth_cancel().await });
    };

    let submit = move |e: FormEvent| {
        e.prevent_default();
        error.set(None);
        let current = mode();
        let new_password = matches!(current, Mode::Create | Mode::Reset);
        if new_password && password() != repeat() {
            return error.set(Some("The two passwords don't match.".into()));
        }
        if new_password && password().chars().count() < 8 {
            return error.set(Some("Use a longer password (at least 8 characters).".into()));
        }
        spawn(async move {
            let (em, pw) = (email(), password());
            if current == Mode::Reset {
                // Same return path as Google/Facebook/Discord: wait for the link.
                waiting_text.set(format!(
                    "We emailed a reset link to {}. Open it on this device and Runway signs you in with your new password.",
                    em.trim()
                ));
                waiting.set(true);
                match bridge::auth_reset_link(&em, &pw).await {
                    Ok(Some(result)) => store.after_sign_in(result),
                    // Android: the app link finishes it (see `main.rs`).
                    Ok(None) => {}
                    Err(e) => {
                        waiting.set(false);
                        error.set(Some(e));
                    }
                }
                return;
            }
            working.set(true);
            let outcome = match current {
                Mode::Create => bridge::auth_sign_up(&em, &pw, name().trim()).await.map(|()| None),
                _ => bridge::auth_sign_in(&em, &pw).await.map(Some),
            };
            working.set(false);
            match outcome {
                Ok(Some(result)) => store.after_sign_in(result),
                Ok(None) => {
                    switch(Mode::SignIn);
                    info.set(Some(format!(
                        "We emailed a confirmation link to {}. Open it (your browser may show an error page afterwards; that's fine), then sign in here.",
                        em.trim()
                    )));
                }
                Err(e) => error.set(Some(e)),
            }
        });
    };

    let current = mode();
    let (title, button) = match current {
        Mode::SignIn => ("Sign in", "Sign in"),
        Mode::Create => ("Create an account", "Create account"),
        Mode::Reset => ("Reset your password", "Email me a reset link"),
    };
    let busy = working() || waiting();

    rsx! {
        main { class: "onboarding",
            div { class: "onboarding-card sign-in-card",
                p { class: "wordmark", "Runway" }
                p { class: "lede", "Your budget, on every device." }

                if waiting() {
                    div { class: "sign-in-waiting", role: "status",
                        p { span { class: "spinner", "aria-hidden": "true" } "{waiting_text}" }
                        button { class: "btn ghost", onclick: cancel, "Cancel" }
                    }
                } else {
                    if current == Mode::SignIn {
                        div { class: "provider-list",
                            {PROVIDERS.iter().map(|&(id, label, logo)| rsx! {
                                button {
                                    key: "{id}",
                                    class: "btn ghost large provider",
                                    disabled: busy,
                                    onclick: move |_| oauth(id),
                                    img { class: "provider-logo", src: logo, alt: "", width: "24", height: "24" }
                                    "Continue with {label}"
                                }
                            })}
                        }
                        p { class: "sign-in-divider", span { "or" } }
                    } else {
                        h1 { class: "sign-in-title", "{title}" }
                    }

                    form { class: "sign-in-form", onsubmit: submit,
                        if let Some(msg) = info() {
                            p { class: "field-hint", role: "status", "{msg}" }
                        }
                        if current == Mode::Create {
                            label { class: "field",
                                span { class: "field-label", "Name" }
                                input {
                                    r#type: "text",
                                    autocomplete: "name",
                                    value: "{name}",
                                    oninput: move |e| name.set(e.value()),
                                }
                            }
                        }
                        label { class: "field",
                                span { class: "field-label", "Email" }
                                input {
                                    r#type: "email",
                                    autocomplete: "email",
                                    required: true,
                                    value: "{email}",
                                    oninput: move |e| { email.set(e.value()); error.set(None); },
                                }
                            }
                        if matches!(current, Mode::SignIn | Mode::Create | Mode::Reset) {
                            label { class: "field",
                                span { class: "field-label", if current == Mode::Reset { "New password" } else { "Password" } }
                                input {
                                    r#type: "password",
                                    autocomplete: if current == Mode::SignIn { "current-password" } else { "new-password" },
                                    required: true,
                                    value: "{password}",
                                    oninput: move |e| { password.set(e.value()); error.set(None); },
                                }
                            }
                        }
                        if matches!(current, Mode::Create | Mode::Reset) {
                            label { class: "field",
                                span { class: "field-label", "Repeat password" }
                                input {
                                    r#type: "password",
                                    autocomplete: "new-password",
                                    required: true,
                                    value: "{repeat}",
                                    oninput: move |e| { repeat.set(e.value()); error.set(None); },
                                }
                            }
                        }
                        if let Some(msg) = error() {
                            p { class: "form-error", role: "alert", Svg { icon: Icon::Alert, size: 16 } "{msg}" }
                        }
                        button { r#type: "submit", class: "btn primary large", disabled: busy,
                            if working() { "Please wait…" } else { "{button}" }
                        }
                    }

                    p { class: "sign-in-links",
                        match current {
                            Mode::SignIn => rsx! {
                                button { class: "btn link", onclick: move |_| switch(Mode::Create), "Create an account" }
                                span { "aria-hidden": "true", " · " }
                                button { class: "btn link", onclick: move |_| switch(Mode::Reset), "Forgot password?" }
                            },
                            _ => rsx! {
                                button { class: "btn link", onclick: move |_| switch(Mode::SignIn), "I already have an account" }
                            },
                        }
                    }
                }
            }
        }
    }
}

/// First sign-in on a device that already has data, to an account that has
/// data too: combine them, or keep only the account's.
#[component]
pub fn FirstSyncChoice() -> Element {
    let store = use_store();
    rsx! {
        main { class: "onboarding",
            div { class: "onboarding-card sign-in-card",
                p { class: "wordmark", "Runway" }
                h1 { class: "sign-in-title", "This device has data too" }
                p { class: "lede",
                    "This account already has Runway data from another device, and this device has data too."
                }
                div { class: "button-row",
                    button { class: "btn primary large", onclick: move |_| store.choose_first_sync(true), "Combine both" }
                    button { class: "btn ghost large", onclick: move |_| store.choose_first_sync(false), "Use only my account's data" }
                }
                p { class: "field-hint",
                    "Combine keeps everything from both. Using only your account's data replaces what's on this device."
                }
            }
        }
    }
}
