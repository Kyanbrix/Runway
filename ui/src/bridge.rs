//! Talks to the Tauri backend when running inside the desktop shell, and falls
//! back to `localStorage` in a plain browser (handy for `dx serve` previews).

use chrono::NaiveDate;
use finance_core::ai::DailyAdvice;
use finance_core::AppData;
use finance_core::auth::User;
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

const ADVICE_KEY: &str = "runway-advice";

/// The AI's advice for the day, kept on this device only.
pub fn read_advice() -> Option<DailyAdvice> {
    serde_json::from_str(&local_storage()?.get_item(ADVICE_KEY).ok()??).ok()
}

pub fn write_advice(advice: Option<&DailyAdvice>) {
    let Some(storage) = local_storage() else { return };
    let _ = match advice.and_then(|a| serde_json::to_string(a).ok()) {
        Some(json) => storage.set_item(ADVICE_KEY, &json),
        None => storage.remove_item(ADVICE_KEY),
    };
}

const HIDDEN_KEY: &str = "runway-hidden-balances";

/// The accounts whose balance is hidden on their card, on this device only.
pub fn read_hidden_balances() -> Vec<u64> {
    let saved = local_storage().and_then(|s| s.get_item(HIDDEN_KEY).ok()?);
    saved.and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default()
}

pub fn write_hidden_balances(ids: &[u64]) {
    let Some(storage) = local_storage() else { return };
    let _ = match serde_json::to_string(ids) {
        Ok(json) if !ids.is_empty() => storage.set_item(HIDDEN_KEY, &json),
        _ => storage.remove_item(HIDDEN_KEY),
    };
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

/// Sends a request body to the AI service (through Runway's server) and returns its raw reply.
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

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct AuthStatus {
    pub signed_in: bool,
    pub user: Option<User>,
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct AuthResult {
    pub user: User,
    /// Another account's data was on this device and has been removed.
    pub wiped: bool,
}

/// `None` outside the desktop or phone app (the browser preview has no accounts).
pub async fn auth_status() -> Option<AuthStatus> {
    if !in_tauri() {
        return None;
    }
    call("auth_status", serde_json::json!({})).await.ok()
}

pub async fn auth_sign_in(email: &str, password: &str) -> Result<AuthResult, String> {
    call("auth_sign_in", serde_json::json!({ "email": email, "password": password })).await
}

pub async fn auth_sign_up(email: &str, password: &str, name: &str) -> Result<(), String> {
    call("auth_sign_up", serde_json::json!({ "email": email, "password": password, "name": name })).await
}

/// Emails a reset link; opening it on this device sets `new_password` and
/// signs in. `Ok(None)` on Android, like `auth_oauth`.
pub async fn auth_reset_link(email: &str, new_password: &str) -> Result<Option<AuthResult>, String> {
    call("auth_reset_link", serde_json::json!({ "email": email, "newPassword": new_password })).await
}

/// `Ok(None)` on Android: the browser comes back through the app link
/// (see `on_auth_callback`).
pub async fn auth_oauth(provider: &str) -> Result<Option<AuthResult>, String> {
    call("auth_oauth", serde_json::json!({ "provider": provider })).await
}

pub async fn auth_oauth_finish(url: &str) -> Result<AuthResult, String> {
    call("auth_oauth_finish", serde_json::json!({ "url": url })).await
}

pub async fn auth_oauth_cancel() {
    let _ = call::<()>("auth_oauth_cancel", serde_json::json!({})).await;
}

pub async fn auth_sign_out() -> Result<(), String> {
    call("auth_sign_out", serde_json::json!({})).await
}

/// Calls `f` with the sign-in link when the Android app is opened by one
/// (`MainActivity.kt` calls `window.runwayAuthCallback(url)`).
pub fn on_auth_callback(f: impl FnMut(String) + 'static) {
    let mut f = f;
    let closure = Closure::<dyn FnMut(JsValue)>::new(move |url: JsValue| {
        if let Some(url) = url.as_string() {
            f(url);
        }
    });
    let _ = js_sys::Reflect::set(&window(), &JsValue::from_str("runwayAuthCallback"), closure.as_ref());
    // Lives as long as the page.
    closure.forget();
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct SyncRead {
    pub data: Option<String>,
    pub rev: Option<i64>,
    pub base: Option<String>,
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

/// The local date and time now.
pub fn now() -> chrono::NaiveDateTime {
    let d = js_sys::Date::new_0();
    today()
        .and_hms_opt(d.get_hours(), d.get_minutes(), d.get_seconds())
        .unwrap_or_else(|| today().and_hms_opt(0, 0, 0).unwrap_or_default())
}

/// Whether this device can show subscription reminders (the phone app).
pub async fn reminders_available() -> bool {
    in_tauri() && call::<bool>("reminders_available", serde_json::json!({})).await.unwrap_or(false)
}

/// Replaces the scheduled subscription reminders. `Ok(false)` when the user
/// hasn't allowed notifications.
pub async fn reminders_schedule(reminders: &[finance_core::subscriptions::Reminder]) -> Result<bool, String> {
    call("reminders_schedule", serde_json::json!({ "reminders": reminders })).await
}

/// Tapping a reminder asks for a page (`subscriptions`). A tap that started
/// the app may arrive before this is installed; it waits in `__runwayOpenPage`.
pub fn on_open_page(f: impl FnMut(String) + 'static) {
    let mut f = f;
    let pending = js_sys::Reflect::get(&window(), &JsValue::from_str("__runwayOpenPage")).ok().and_then(|v| v.as_string());
    let closure = Closure::<dyn FnMut(JsValue)>::new(move |page: JsValue| {
        if let Some(page) = page.as_string() {
            let _ = js_sys::Reflect::set(&window(), &JsValue::from_str("__runwayOpenPage"), &JsValue::NULL);
            f(page);
        }
    });
    let _ = js_sys::Reflect::set(&window(), &JsValue::from_str("runwayOpenPage"), closure.as_ref());
    if let Some(page) = pending {
        let _ = closure.as_ref().unchecked_ref::<js_sys::Function>().call1(&JsValue::NULL, &JsValue::from_str(&page));
    }
    // Lives as long as the page.
    closure.forget();
}

/// Calls `f` with pictures shared to the phone app, now and later.
/// `MainActivity.kt` keeps them until they're collected here.
pub fn on_shared_images(f: impl FnMut(Vec<Vec<u8>>) + 'static) {
    let mut f = f;
    let closure = Closure::<dyn FnMut(JsValue)>::new(move |count: JsValue| {
        let count = count.as_f64().unwrap_or(0.0) as u32;
        let images: Vec<Vec<u8>> = (0..count).filter_map(shared_image).collect();
        let _ = android("clearSharedImages", &[]);
        f(images);
    });
    let _ = js_sys::Reflect::set(&window(), &JsValue::from_str("runwaySharedImages"), closure.as_ref());
    // Lives as long as the page.
    closure.forget();
}

fn shared_image(index: u32) -> Option<Vec<u8>> {
    use base64::Engine;
    let text = android("sharedImage", &[JsValue::from_f64(index as f64)])?.as_string()?;
    base64::engine::general_purpose::STANDARD.decode(text).ok().filter(|b| !b.is_empty())
}

/// Calls a method of `window.RunwayAndroid`. `None` on other systems.
fn android(method: &str, args: &[JsValue]) -> Option<JsValue> {
    let host = js_sys::Reflect::get(&window(), &JsValue::from_str("RunwayAndroid")).ok().filter(|h| h.is_object())?;
    let method: js_sys::Function = js_sys::Reflect::get(&host, &JsValue::from_str(method)).ok()?.dyn_into().ok()?;
    let list = js_sys::Array::new();
    args.iter().for_each(|a| {
        list.push(a);
    });
    js_sys::Reflect::apply(&method, &host, &list).ok()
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
