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
}
