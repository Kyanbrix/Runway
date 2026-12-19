//! Browser round trips: signing in with Google, Facebook or Discord, and
//! password-reset links from email. Desktop: the browser comes
//! back to a one-shot listener on 127.0.0.1. Android: it comes back through
//! the app's `app.runway.budget://auth/callback` link (see `MainActivity.kt`).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use finance_core::auth::{CANCELLED, Session, authorize_url, parse_callback, pkce_challenge, pkce_verifier};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Notify;

use crate::supabase;

const PROVIDERS: [&str; 3] = ["google", "facebook", "discord"];
/// How long to wait for the browser before giving up. A reset link has to
/// arrive by email first, so it gets longer.
pub const SIGN_IN_WAIT: Duration = Duration::from_secs(5 * 60);
pub const RESET_WAIT: Duration = Duration::from_secs(20 * 60);
#[cfg(mobile)]
pub const APP_REDIRECT: &str = "app.runway.budget://auth/callback";

/// How a browser round trip starts.
pub enum Start {
    /// Sign in with Google, Facebook or Discord.
    Provider(String),
    /// Email a password-reset link.
    Recovery { email: String },
}

/// The browser round trip in progress, if any.
#[derive(Default)]
pub struct OAuthState {
    /// Desktop: wakes the waiting listener to cancel it.
    cancel: Mutex<Option<Arc<Notify>>>,
    /// Android: the PKCE verifier until the app link comes back.
    #[cfg_attr(desktop, allow(dead_code))]
    verifier: Mutex<Option<String>>,
    /// Android: the new password to set once a reset link comes back.
    #[cfg_attr(desktop, allow(dead_code))]
    new_password: Mutex<Option<String>>,
}

impl OAuthState {
    /// Cancels a waiting desktop round trip (it then returns `CANCELLED`).
    pub fn cancel(&self) {
        if let Some(cancel) = self.cancel.lock().unwrap().take() {
            cancel.notify_one();
        }
    }
}

fn new_verifier() -> Result<String, String> {
    let mut random = [0u8; 32];
    getrandom::fill(&mut random).map_err(|e| format!("No random numbers available: {e}"))?;
    Ok(pkce_verifier(&random))
}

fn open_browser(app: &tauri::AppHandle, url: &str) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| format!("Couldn't open your browser: {e}"))
}

/// Opens the provider's sign-in page, or has Supabase email a reset link.
async fn begin(app: &tauri::AppHandle, start: &Start, redirect: &str, challenge: &str) -> Result<(), String> {
    match start {
        Start::Provider(provider) => {
            if !PROVIDERS.contains(&provider.as_str()) {
                return Err(format!("Runway can't sign in with {provider}."));
            }
            open_browser(app, &authorize_url(supabase::URL, provider, redirect, challenge))
        }
        Start::Recovery { email } => supabase::request_recovery_link(email, redirect, challenge).await,
    }
}

/// Desktop: starts the round trip and waits for the browser to come back to a
/// one-shot listener with a code, then exchanges it for a session.
#[cfg(desktop)]
pub async fn run(app: &tauri::AppHandle, state: &OAuthState, start: Start, wait: Duration) -> Result<Session, String> {
    state.cancel();
    let cancel = Arc::new(Notify::new());
    *state.cancel.lock().unwrap() = Some(cancel.clone());
    let listener = TcpListener::bind("127.0.0.1:0").await.map_err(|e| format!("Couldn't start sign-in: {e}"))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let verifier = new_verifier()?;
    let redirect = format!("http://127.0.0.1:{port}/auth/callback");
    let code = match begin(app, &start, &redirect, &pkce_challenge(&verifier)).await {
        Ok(()) => wait_for_code(listener, cancel, wait).await,
        Err(e) => Err(e),
    };
    state.cancel.lock().unwrap().take();
    supabase::exchange_code(&code?, &verifier).await
}

/// Android: starts the round trip; `finish` completes it when the app link
/// comes back. `new_password` is set after a reset link returns.
#[cfg(mobile)]
pub async fn start(app: &tauri::AppHandle, state: &OAuthState, start: Start, new_password: Option<String>) -> Result<(), String> {
    let verifier = new_verifier()?;
    begin(app, &start, APP_REDIRECT, &pkce_challenge(&verifier)).await?;
    *state.verifier.lock().unwrap() = Some(verifier);
    *state.new_password.lock().unwrap() = new_password;
    Ok(())
}

/// Android: the session from a returning app link, with the new password set
/// if this was a reset.
#[cfg(mobile)]
pub async fn finish(state: &OAuthState, url: &str) -> Result<Session, String> {
    let verifier = state.verifier.lock().unwrap().take().ok_or(CANCELLED)?;
    let new_password = state.new_password.lock().unwrap().take();
    let code = parse_callback(url)?;
    let session = supabase::exchange_code(&code, &verifier).await?;
    if let Some(password) = new_password {
        supabase::set_password(&session, &password).await?;
    }
    Ok(session)
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn page(message: &str) -> String {
    format!(
        "<!doctype html><meta charset=utf-8><title>Runway</title>\
         <body style=\"font-family:system-ui,sans-serif;text-align:center;padding:4rem 1rem\">\
         <h1 style=\"font-size:1.4rem\">{}</h1></body>",
        escape(message)
    )
}

/// Serves the browser's return trip: answers each request, and resolves with
/// the code (or error) from the first `/auth/callback` request. Ends with
/// `CANCELLED` when `cancel` fires or `timeout` passes.
pub async fn wait_for_code(listener: TcpListener, cancel: Arc<Notify>, timeout: Duration) -> Result<String, String> {
    let serve = async {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else { continue };
            let mut buf = Vec::new();
            let mut chunk = [0u8; 1024];
            while !buf.windows(4).any(|w| w == b"\r\n\r\n") && buf.len() < 16 * 1024 {
                match stream.read(&mut chunk).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => buf.extend_from_slice(&chunk[..n]),
                }
            }
            let request = String::from_utf8_lossy(&buf);
            let target = request.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("");
            if !target.starts_with("/auth/callback") {
                let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                continue;
            }
            let result = parse_callback(target);
            let body = match &result {
                Ok(_) => page("You're signed in to Runway. You can close this tab."),
                Err(e) => page(e),
            };
            let reply = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(reply.as_bytes()).await;
            let _ = stream.shutdown().await;
            return result;
        }
    };
    tokio::select! {
        result = serve => result,
        _ = cancel.notified() => Err(CANCELLED.into()),
        _ = tokio::time::sleep(timeout) => Err(CANCELLED.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::sync::Notify;

    #[test]
    fn listener_returns_code_from_browser_request() {
        tauri::async_runtime::block_on(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let cancel = Arc::new(Notify::new());
            let wait = tauri::async_runtime::spawn(wait_for_code(listener, cancel, Duration::from_secs(5)));
            // A browser asking for the icon first must not end the wait.
            let mut icon = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
            icon.write_all(b"GET /favicon.ico HTTP/1.1\r\nHost: x\r\n\r\n").await.unwrap();
            let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
            stream.write_all(b"GET /auth/callback?code=abc HTTP/1.1\r\nHost: x\r\n\r\n").await.unwrap();
            let mut reply = String::new();
            stream.read_to_string(&mut reply).await.unwrap();
            assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
            assert!(reply.contains("You're signed in to Runway."));
            assert_eq!(wait.await.unwrap(), Ok("abc".to_string()));
        });
    }

    #[test]
    fn cancel_ends_the_wait() {
        tauri::async_runtime::block_on(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let cancel = Arc::new(Notify::new());
            let wait = tauri::async_runtime::spawn(wait_for_code(listener, cancel.clone(), Duration::from_secs(5)));
            tokio::time::sleep(Duration::from_millis(50)).await;
            cancel.notify_one();
            assert_eq!(wait.await.unwrap(), Err(finance_core::auth::CANCELLED.to_string()));
        });
    }

    #[test]
    fn timeout_ends_the_wait() {
        tauri::async_runtime::block_on(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let got = wait_for_code(listener, Arc::new(Notify::new()), Duration::from_millis(50)).await;
            assert_eq!(got, Err(finance_core::auth::CANCELLED.to_string()));
        });
    }
}
