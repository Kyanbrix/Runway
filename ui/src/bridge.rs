//! Talks to the Tauri backend when running inside the desktop shell, and falls
//! back to `localStorage` in a plain browser (handy for `dx serve` previews).

use chrono::NaiveDate;
use finance_core::AppData;
use wasm_bindgen::prelude::*;

const STORAGE_KEY: &str = "runway-data";

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "core"], catch)]
    async fn invoke(cmd: &str, args: JsValue) -> Result<JsValue, JsValue>;
}

fn window() -> web_sys::Window {
    web_sys::window().expect("no window")
}

pub fn in_tauri() -> bool {
    js_sys::Reflect::has(&window(), &JsValue::from_str("__TAURI__")).unwrap_or(false)
}

fn js_error(e: JsValue) -> String {
    e.as_string().unwrap_or_else(|| format!("{e:?}"))
}

fn local_storage() -> Option<web_sys::Storage> {
    window().local_storage().ok().flatten()
}

fn parse(json: &str) -> Result<AppData, String> {
    serde_json::from_str::<AppData>(json)
        .map(AppData::normalize)
        .map_err(|e| format!("Saved data couldn't be read: {e}"))
}

pub async fn load() -> Result<Option<AppData>, String> {
    if in_tauri() {
        let value = invoke("load_data", JsValue::NULL).await.map_err(js_error)?;
        match value.as_string() {
            Some(json) => parse(&json).map(Some),
            None => Ok(None),
        }
    } else {
        match local_storage().and_then(|s| s.get_item(STORAGE_KEY).ok().flatten()) {
            Some(json) => parse(&json).map(Some),
            None => Ok(None),
        }
    }
}

pub async fn save(data: &AppData) -> Result<(), String> {
    let json = serde_json::to_string(data).map_err(|e| e.to_string())?;
    if in_tauri() {
        let args = js_sys::Object::new();
        js_sys::Reflect::set(&args, &JsValue::from_str("json"), &JsValue::from_str(&json))
            .map_err(js_error)?;
        invoke("save_data", args.into()).await.map_err(js_error)?;
        Ok(())
    } else {
        local_storage()
            .ok_or_else(|| "Browser storage is unavailable.".to_string())?
            .set_item(STORAGE_KEY, &json)
            .map_err(js_error)
    }
}

/// Where data is kept, for the Settings page.
pub async fn data_location() -> String {
    if in_tauri() {
        match invoke("data_location", JsValue::NULL).await {
            Ok(v) => v.as_string().unwrap_or_default(),
            Err(e) => js_error(e),
        }
    } else {
        "This browser's local storage (preview mode)".to_string()
    }
}

/// Whether the desktop shell has an AI key, and which model it uses.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct AiStatus {
    pub configured: bool,
    pub model: String,
    pub key_file: String,
}

/// `None` outside the desktop app: AI calls need the shell, which holds the key.
pub async fn ai_status() -> Option<AiStatus> {
    if !in_tauri() {
        return None;
    }
    let value = invoke("ai_status", JsValue::NULL).await.ok()?;
    let json = js_sys::JSON::stringify(&value).ok()?.as_string()?;
    serde_json::from_str(&json).ok()
}

/// Sends a request body to the AI service and returns its raw reply.
pub async fn ai_review(body: &str) -> Result<String, String> {
    let args = js_sys::Object::new();
    js_sys::Reflect::set(&args, &JsValue::from_str("body"), &JsValue::from_str(body)).map_err(js_error)?;
    let value = invoke("ai_review", args.into()).await.map_err(js_error)?;
    value.as_string().ok_or_else(|| "The AI service sent nothing back.".to_string())
}

/// Calls a desktop/phone shell command with named arguments and decodes its JSON reply.
async fn call<T: serde::de::DeserializeOwned>(cmd: &str, args: serde_json::Value) -> Result<T, String> {
    let args = js_sys::JSON::parse(&args.to_string()).map_err(js_error)?;
    let value = invoke(cmd, args).await.map_err(js_error)?;
    let json = if value.is_undefined() || value.is_null() {
        "null".to_string()
    } else {
        js_sys::JSON::stringify(&value).map_err(js_error)?.as_string().unwrap_or_default()
    };
    serde_json::from_str(&json).map_err(|e| e.to_string())
}

/// Saves the OpenAI key on this device (an empty key removes it).
pub async fn set_ai_key(key: &str) -> Result<(), String> {
    call("set_ai_key", serde_json::json!({ "key": key })).await
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct SyncStatus {
    pub on: bool,
    /// The sync database's host, when sync is on.
    pub host: Option<String>,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct SyncCheck {
    /// Another device already stored data there.
    pub has_data: bool,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct SyncRead {
    pub data: Option<String>,
    pub rev: Option<i64>,
    pub base: Option<String>,
}

/// `None` outside the desktop or phone app.
pub async fn sync_status() -> Option<SyncStatus> {
    if !in_tauri() {
        return None;
    }
    call("sync_status", serde_json::json!({})).await.ok()
}

/// Checks the connection string and passphrase without turning sync on.
pub async fn sync_check(url: &str, passphrase: &str) -> Result<SyncCheck, String> {
    call("sync_check", serde_json::json!({ "url": url, "passphrase": passphrase })).await
}

pub async fn sync_enable(url: &str, passphrase: &str) -> Result<(), String> {
    call("sync_enable", serde_json::json!({ "url": url, "passphrase": passphrase })).await
}

pub async fn sync_disable() -> Result<(), String> {
    call("sync_disable", serde_json::json!({})).await
}

pub async fn sync_read() -> Result<SyncRead, String> {
    call("sync_read", serde_json::json!({})).await
}

/// `Ok(false)` when another device wrote first: read and merge again.
pub async fn sync_commit(json: &str, write_shared: bool, rev: Option<i64>) -> Result<bool, String> {
    call("sync_commit", serde_json::json!({ "json": json, "writeShared": write_shared, "rev": rev })).await
}

/// `window.RunwayAndroid`, added by the Android app (see `MainActivity.kt`).
fn android_bridge() -> Option<JsValue> {
    js_sys::Reflect::get(&window(), &JsValue::from_str("RunwayAndroid"))
        .ok()
        .filter(|v| v.is_object())
}

pub fn scroll_to_top() {
    window().scroll_to_with_x_and_y(0.0, 0.0);
}

/// The app is in view and focused (not minimized, behind another window, or
/// in the phone's background).
pub fn page_active() -> bool {
    let Some(doc) = window().document() else { return false };
    let hidden = js_sys::Reflect::get(&doc, &JsValue::from_str("hidden")).ok().and_then(|v| v.as_bool());
    hidden != Some(true) && doc.has_focus().unwrap_or(true)
}

/// Today's date in the user's local time zone.
pub fn today() -> NaiveDate {
    let d = js_sys::Date::new_0();
    NaiveDate::from_ymd_opt(d.get_full_year() as i32, d.get_month() + 1, d.get_date())
        .unwrap_or(NaiveDate::from_ymd_opt(2026, 1, 1).unwrap())
}

pub fn prefers_dark() -> bool {
    window()
        .match_media("(prefers-color-scheme: dark)")
        .ok()
        .flatten()
        .map(|m| m.matches())
        .unwrap_or(false)
}

/// Sets `data-theme` on `<html>` so the page background follows the theme too.
pub fn apply_theme(dark: bool) {
    if let Some(el) = window().document().and_then(|d| d.document_element()) {
        let _ = el.set_attribute("data-theme", if dark { "dark" } else { "light" });
    }
    // On Android, match the status and gesture bars to the theme.
    if let Some(bridge) = android_bridge()
        && let Ok(f) = js_sys::Reflect::get(&bridge, &JsValue::from_str("setTheme"))
        && let Ok(f) = f.dyn_into::<js_sys::Function>()
    {
        let _ = f.call1(&bridge, &JsValue::from_bool(dark));
    }
}
