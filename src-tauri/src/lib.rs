//! Tauri shell for Runway. The UI is the Dioxus app in `../ui`; this side owns
//! the window, saving data to the user's app-data folder, and calls to the AI
//! service and the sync database (so keys never reach the web view).

mod cloud;

use std::path::{Path, PathBuf};
use std::time::Duration;

use finance_core::{ai, persist};
use serde::Serialize;
use tauri::Manager;

/// File in the app-data folder holding `OPENAI_API_KEY=...` (and optionally
/// `OPENAI_MODEL=...`) for the installed app.
const AI_KEY_FILE: &str = "openai.env";
const OPENAI_URL: &str = "https://api.openai.com/v1/responses";
/// This device's link to the synced copy: connection string and key (not synced).
const SYNC_LINK_FILE: &str = "sync-link.json";
/// The last shared version this device saw, for merging.
const SYNC_BASE_FILE: &str = "sync-base.json";

fn data_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map_err(|e| format!("Couldn't find the app data folder: {e}"))
}

/// Replaces a file in the app-data folder in one step, readable only by this
/// user (it may hold a key).
fn write_private(dir: &Path, name: &str, text: &str) -> Result<(), String> {
    use std::io::Write;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!("{name}.tmp"));
    {
        let mut f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            f.set_permissions(std::fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
        }
        f.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
    }
    std::fs::rename(&tmp, dir.join(name)).map_err(|e| e.to_string())
}

fn remove_if_present(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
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

/// A setting from the environment (a `.env` in the working folder during
/// development) or else from `openai.env` in the app-data folder.
fn ai_setting(app: &tauri::AppHandle, name: &str) -> Option<String> {
    if let Some(v) = std::env::var(name).ok().filter(|v| !v.trim().is_empty()) {
        return Some(v.trim().to_string());
    }
    let path = data_dir(app).ok()?.join(AI_KEY_FILE);
    dotenvy::from_path_iter(path)
        .ok()?
        .flatten()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

#[derive(Serialize)]
struct AiStatus {
    configured: bool,
    model: String,
    key_file: String,
}

#[tauri::command]
fn ai_status(app: tauri::AppHandle) -> AiStatus {
    AiStatus {
        configured: ai_setting(&app, "OPENAI_API_KEY").is_some(),
        model: ai_setting(&app, "OPENAI_MODEL").unwrap_or_else(|| ai::DEFAULT_MODEL.to_string()),
        key_file: data_dir(&app).map(|d| d.join(AI_KEY_FILE).display().to_string()).unwrap_or_default(),
    }
}

/// Sends a request body built by `finance_core::ai::request_body` and returns
/// the service's raw reply (errors included) for `ai::parse_response`.
#[tauri::command]
async fn ai_review(app: tauri::AppHandle, body: String) -> Result<String, String> {
    let key = ai_setting(&app, "OPENAI_API_KEY")
        .ok_or_else(|| format!("No OpenAI API key found. Add OPENAI_API_KEY to {AI_KEY_FILE} in the app data folder."))?;
    let mut body: serde_json::Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    if let Some(model) = ai_setting(&app, "OPENAI_MODEL") {
        body["model"] = model.into();
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(180))
        .build()
        .map_err(|e| e.to_string())?;
    let reply = client
        .post(OPENAI_URL)
        .bearer_auth(key)
        .header("Content-Type", "application/json")
        .body(body.to_string())
        .send()
        .await
        .map_err(|e| {
            if e.is_timeout() {
                "The AI took too long to answer. Try again.".to_string()
            } else {
                "Couldn't reach the AI service. Check your internet connection.".to_string()
            }
        })?;
    reply.text().await.map_err(|e| e.to_string())
}

/// Saves the OpenAI key (or removes it with an empty key) in the app-data
/// folder, readable only by this user.
#[tauri::command]
fn set_ai_key(app: tauri::AppHandle, key: String) -> Result<(), String> {
    let dir = data_dir(&app)?;
    let path = dir.join(AI_KEY_FILE);
    let key = key.trim();
    if key.is_empty() {
        return remove_if_present(&path);
    }
    if !key.starts_with("sk-") || key.contains(char::is_whitespace) {
        return Err("That doesn't look like an OpenAI API key. It starts with sk-.".into());
    }
    // Keep any other settings in the file, e.g. OPENAI_MODEL.
    let mut lines: Vec<String> = std::fs::read_to_string(&path)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.trim_start().starts_with("OPENAI_API_KEY="))
        .map(str::to_string)
        .collect();
    lines.insert(0, format!("OPENAI_API_KEY={key}"));
    write_private(&dir, AI_KEY_FILE, &(lines.join("\n") + "\n"))
}

fn sync_link(app: &tauri::AppHandle) -> Option<cloud::Link> {
    let text = std::fs::read_to_string(data_dir(app).ok()?.join(SYNC_LINK_FILE)).ok()?;
    serde_json::from_str(&text).ok()
}

fn require_link(app: &tauri::AppHandle) -> Result<cloud::Link, String> {
    sync_link(app).ok_or_else(|| "Sync is off.".to_string())
}

#[derive(Serialize)]
struct SyncStatus {
    on: bool,
    /// The database's host, when sync is on.
    host: Option<String>,
}

#[tauri::command]
fn sync_status(app: tauri::AppHandle) -> SyncStatus {
    let link = sync_link(&app);
    SyncStatus { on: link.is_some(), host: link.and_then(|l| cloud::host(&l.url)) }
}

#[derive(Serialize)]
struct SyncCheck {
    /// Another device already stored data there.
    has_data: bool,
}

/// Checks the connection string and passphrase without turning sync on.
#[tauri::command]
async fn sync_check(url: String, passphrase: String) -> Result<SyncCheck, String> {
    let (_, has_data) = cloud::link(&url, &passphrase).await?;
    Ok(SyncCheck { has_data })
}

/// Turns sync on. Forgets the previous base: the first sync decides what's shared.
#[tauri::command]
async fn sync_enable(app: tauri::AppHandle, url: String, passphrase: String) -> Result<(), String> {
    let (link, _) = cloud::link(&url, &passphrase).await?;
    let dir = data_dir(&app)?;
    remove_if_present(&dir.join(SYNC_BASE_FILE))?;
    let json = serde_json::to_string_pretty(&link).map_err(|e| e.to_string())?;
    write_private(&dir, SYNC_LINK_FILE, &json)
}

/// Turns sync off on this device. The synced copy stays in the database.
#[tauri::command]
fn sync_disable(app: tauri::AppHandle) -> Result<(), String> {
    let dir = data_dir(&app)?;
    remove_if_present(&dir.join(SYNC_LINK_FILE))?;
    remove_if_present(&dir.join(SYNC_BASE_FILE))
}

#[derive(Serialize)]
struct SyncRead {
    /// The shared data, if a device has stored any yet.
    data: Option<String>,
    /// The revision to write over (see `sync_commit`).
    rev: Option<i64>,
    /// The last shared version this device saw.
    base: Option<String>,
}

#[tauri::command]
async fn sync_read(app: tauri::AppHandle) -> Result<SyncRead, String> {
    let link = require_link(&app)?;
    let shared = cloud::read(&link).await?;
    let base = std::fs::read_to_string(data_dir(&app)?.join(SYNC_BASE_FILE)).ok();
    Ok(SyncRead { data: shared.data, rev: shared.rev, base })
}

/// Records `json` as the new shared version: stores it over revision `rev`
/// when `write_shared` (it may already match), then remembers it as the base.
/// Returns `false`, changing nothing, if another device wrote first.
#[tauri::command]
async fn sync_commit(app: tauri::AppHandle, json: String, write_shared: bool, rev: Option<i64>) -> Result<bool, String> {
    let link = require_link(&app)?;
    if write_shared && !cloud::write(&link, &json, rev).await? {
        return Ok(false);
    }
    write_private(&data_dir(&app)?, SYNC_BASE_FILE, &json)?;
    Ok(true)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // During development the key comes from the project's `.env`.
    let _ = dotenvy::dotenv();
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            load_data,
            save_data,
            data_location,
            ai_status,
            ai_review,
            set_ai_key,
            sync_status,
            sync_check,
            sync_enable,
            sync_disable,
            sync_read,
            sync_commit
        ])
        .run(tauri::generate_context!())
        .expect("error while running Runway");
}
