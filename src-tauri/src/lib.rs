//! Tauri shell for Runway. The UI is the Dioxus app in `../ui`; this side owns
//! the window, saving data to the user's app-data folder, and calls to the AI
//! service (so the API key never reaches the web view).

use std::path::PathBuf;
use std::time::Duration;

use finance_core::{ai, persist};
use serde::Serialize;
use tauri::Manager;

/// File in the app-data folder holding `OPENAI_API_KEY=...` (and optionally
/// `OPENAI_MODEL=...`) for the installed app.
const AI_KEY_FILE: &str = "openai.env";
const OPENAI_URL: &str = "https://api.openai.com/v1/responses";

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
            ai_review
        ])
        .run(tauri::generate_context!())
        .expect("error while running Runway");
}
