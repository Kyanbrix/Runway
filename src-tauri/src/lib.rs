//! Tauri shell for Runway. The UI is the Dioxus app in `../ui`; this side owns
//! the window, saving data to the user's app-data folder, signing in, and calls
//! to Runway's Supabase project (so tokens never reach the web view).

mod auth;
mod files;
mod oauth;
mod reminders;
mod supabase;

use std::path::PathBuf;

use finance_core::auth::{Session, User};
use finance_core::persist;
use serde::Serialize;
use tauri::Manager;

use files::{remove_if_present, write_private};

/// Files from earlier versions: the Neon sync link and the on-device OpenAI key.
const OLD_FILES: [&str; 2] = ["sync-link.json", "openai.env"];

fn data_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map_err(|e| format!("Couldn't find the app data folder: {e}"))
}

/// Returns the saved data as JSON, or `None` on first run.
#[tauri::command]
fn load_data(app: tauri::AppHandle) -> Result<Option<String>, String> {
    let dir = data_dir(&app)?;
    match persist::load(&dir)? {
        Some(data) => serde_json::to_string(&data)
            .map(Some)
            .map_err(|e| e.to_string()),
        None => Ok(None),
    }
}

#[tauri::command]
fn save_data(app: tauri::AppHandle, json: String) -> Result<(), String> {
    persist::save(&data_dir(&app)?, &json)
}

/// Where the data file lives, shown in Settings.
#[tauri::command]
fn data_location(app: tauri::AppHandle) -> Result<String, String> {
    Ok(persist::data_path(&data_dir(&app)?).display().to_string())
}

#[derive(Serialize)]
struct AuthStatus {
    signed_in: bool,
    user: Option<User>,
}

/// Who is signed in on this device. No network: works offline.
#[tauri::command]
fn auth_status(app: tauri::AppHandle) -> AuthStatus {
    let user = data_dir(&app).ok().and_then(|d| auth::load(&d)).map(|s| s.user);
    AuthStatus { signed_in: user.is_some(), user }
}

#[derive(Serialize)]
struct AuthResult {
    user: User,
    /// Another account's data was on this device and has been removed.
    wiped: bool,
}

/// Claims this device's data for the new session's account, then keeps the
/// session. In that order: if claiming fails, no session is left behind that
/// could sync another account's data into this one.
fn signed_in(app: &tauri::AppHandle, session: Session) -> Result<AuthResult, String> {
    let dir = data_dir(app)?;
    let wiped = auth::claim(&dir, &session.user.id)?;
    auth::save(&dir, &session)?;
    Ok(AuthResult { user: session.user, wiped })
}

fn email_of(email: &str) -> Result<String, String> {
    let email = email.trim().to_lowercase();
    if email.contains('@') { Ok(email) } else { Err("Enter your email address.".into()) }
}

#[tauri::command]
async fn auth_sign_in(app: tauri::AppHandle, email: String, password: String) -> Result<AuthResult, String> {
    let session = supabase::sign_in_password(&email_of(&email)?, &password).await?;
    signed_in(&app, session)
}

/// Creates an account; Supabase emails a confirmation link, then the user signs in.
#[tauri::command]
async fn auth_sign_up(email: String, password: String, name: String) -> Result<(), String> {
    supabase::sign_up(&email_of(&email)?, &password, name.trim()).await
}

/// Signs in with Google, Facebook or Discord. On desktop this waits for the
/// browser and returns the result; on Android it returns `None` and the app
/// link finishes it through `auth_oauth_finish`.
#[tauri::command]
async fn auth_oauth(
    app: tauri::AppHandle,
    state: tauri::State<'_, oauth::OAuthState>,
    provider: String,
) -> Result<Option<AuthResult>, String> {
    browser_round_trip(app, &state, oauth::Start::Provider(provider), None, oauth::SIGN_IN_WAIT).await
}

/// Emails a password-reset link. Opening it (on this device) brings the user
/// back, sets `new_password` and signs in. Same return path as `auth_oauth`.
#[tauri::command]
async fn auth_reset_link(
    app: tauri::AppHandle,
    state: tauri::State<'_, oauth::OAuthState>,
    email: String,
    new_password: String,
) -> Result<Option<AuthResult>, String> {
    if new_password.chars().count() < 8 {
        return Err("Use a longer password (at least 8 characters).".into());
    }
    let start = oauth::Start::Recovery { email: email_of(&email)? };
    browser_round_trip(app, &state, start, Some(new_password), oauth::RESET_WAIT).await
}

async fn browser_round_trip(
    app: tauri::AppHandle,
    state: &oauth::OAuthState,
    start: oauth::Start,
    new_password: Option<String>,
    wait: std::time::Duration,
) -> Result<Option<AuthResult>, String> {
    #[cfg(desktop)]
    {
        let session = oauth::run(&app, state, start, wait).await?;
        if let Some(password) = new_password {
            supabase::set_password(&session, &password).await?;
        }
        signed_in(&app, session).map(Some)
    }
    #[cfg(mobile)]
    {
        let _ = wait;
        oauth::start(&app, state, start, new_password).await?;
        Ok(None)
    }
}

#[tauri::command]
async fn auth_oauth_finish(
    app: tauri::AppHandle,
    state: tauri::State<'_, oauth::OAuthState>,
    url: String,
) -> Result<AuthResult, String> {
    #[cfg(mobile)]
    {
        let session = oauth::finish(&state, &url).await?;
        signed_in(&app, session)
    }
    #[cfg(desktop)]
    {
        let _ = (app, state, url);
        Err("Sign-in links are only used on Android.".into())
    }
}

#[tauri::command]
fn auth_oauth_cancel(state: tauri::State<'_, oauth::OAuthState>) {
    state.cancel();
}

/// Signs out and removes this account's data from the device (it stays in the account).
#[tauri::command]
async fn auth_sign_out(app: tauri::AppHandle) -> Result<(), String> {
    let dir = data_dir(&app)?;
    if let Some(session) = auth::load(&dir) {
        supabase::sign_out(&session).await;
    }
    auth::clear(&dir)?;
    remove_if_present(&dir.join(auth::OWNER_FILE))?;
    remove_if_present(&dir.join(auth::BASE_FILE))?;
    persist::remove_all(&dir)
}

#[derive(Serialize)]
struct SyncRead {
    /// The account's data, if a device has stored any yet.
    data: Option<String>,
    /// The revision to write over (see `sync_commit`).
    rev: Option<i64>,
    /// The last shared version this device saw.
    base: Option<String>,
}

#[tauri::command]
async fn sync_read(app: tauri::AppHandle) -> Result<SyncRead, String> {
    let dir = data_dir(&app)?;
    let session = auth::current(&dir).await?;
    let remote = supabase::read_data(&session).await?;
    let base = std::fs::read_to_string(dir.join(auth::BASE_FILE)).ok();
    Ok(SyncRead { data: remote.data, rev: remote.rev, base })
}

/// Records `json` as the new shared version: stores it over revision `rev`
/// when `write_shared` (it may already match), then remembers it as the base.
/// Returns `false`, changing nothing, if another device wrote first.
#[tauri::command]
async fn sync_commit(app: tauri::AppHandle, json: String, write_shared: bool, rev: Option<i64>) -> Result<bool, String> {
    let dir = data_dir(&app)?;
    let session = auth::current(&dir).await?;
    if write_shared && !supabase::write_data(&session, &json, rev).await? {
        return Ok(false);
    }
    write_private(&dir, auth::BASE_FILE, &json)?;
    Ok(true)
}

/// Sends a chat request built by `finance_core::ai::chat_request` through
/// Runway's server and returns the raw reply for `ai::parse_chat_response`.
#[tauri::command]
async fn ai_review(app: tauri::AppHandle, body: String) -> Result<String, String> {
    let session = auth::current(&data_dir(&app)?).await?;
    supabase::ai_review(&session, &body).await
}

/// Removes files from earlier versions. A sync base without an owner came
/// from the old Neon sync and mustn't be merged against.
fn remove_old_files(app: &tauri::AppHandle) {
    let Ok(dir) = data_dir(app) else { return };
    for name in OLD_FILES {
        let _ = remove_if_present(&dir.join(name));
    }
    if !dir.join(auth::OWNER_FILE).exists() {
        let _ = remove_if_present(&dir.join(auth::BASE_FILE));
    }
}

/// Whether this device can remind about subscriptions (the phone app).
#[tauri::command]
fn reminders_available() -> bool {
    cfg!(mobile)
}

/// Replaces the scheduled subscription reminders. `false` when notifications
/// aren't allowed (or on desktop). Async so a permission prompt never blocks
/// the main thread.
#[tauri::command]
async fn reminders_schedule(app: tauri::AppHandle, reminders: Vec<reminders::ReminderIn>) -> Result<bool, String> {
    reminders::schedule(&app, &data_dir(&app)?, reminders)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .manage(oauth::OAuthState::default())
        .setup(|app| {
            remove_old_files(app.handle());
            #[cfg(mobile)]
            reminders::route_taps(app.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            load_data,
            save_data,
            data_location,
            auth_status,
            auth_sign_in,
            auth_sign_up,
            auth_reset_link,
            auth_oauth,
            auth_oauth_finish,
            auth_oauth_cancel,
            auth_sign_out,
            sync_read,
            sync_commit,
            ai_review,
            reminders_available,
            reminders_schedule
        ])
        .run(tauri::generate_context!())
        .expect("error while running Runway");
}
