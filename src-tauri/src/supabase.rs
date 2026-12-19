//! Calls to Runway's Supabase project: Auth (sign-in, tokens), the
//! `user_data` table (one row per account, guarded by row-level security),
//! and the `ai-review` Edge Function, which holds the OpenAI key.

use std::sync::OnceLock;
use std::time::Duration;

use finance_core::auth::{Session, auth_error_message, session_from_token_response, sync_insert_lost_race};
use serde_json::{Value, json};

/// Public by design (the publishable key only identifies the project; row-level
/// security and the Edge Function's checks do the guarding).
pub const URL: &str = match option_env!("SUPABASE_URL") {
    Some(url) => url,
    None => "https://msysbulwsyzyhgdotwsu.supabase.co",
};
pub const KEY: &str = match option_env!("SUPABASE_PUBLISHABLE_KEY") {
    Some(key) => key,
    None => "sb_publishable_iQmkM69dtY2QLN84l9LZQw_hBTBJyuC",
};

const OFFLINE: &str = "Couldn't reach Runway's server. Check your internet connection.";

fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .expect("HTTP client")
    })
}

fn post(path: &str) -> reqwest::RequestBuilder {
    client().post(format!("{URL}{path}")).header("apikey", KEY).header("Content-Type", "application/json")
}

fn network_error(e: reqwest::Error) -> String {
    if e.is_timeout() { "Runway's server took too long to answer. Try again.".into() } else { OFFLINE.into() }
}

/// Status and body of a reply, or the network problem in plain words.
async fn send(req: reqwest::RequestBuilder) -> Result<(u16, String), String> {
    let reply = req.send().await.map_err(network_error)?;
    let status = reply.status().as_u16();
    let body = reply.text().await.map_err(network_error)?;
    Ok((status, body))
}

/// A sign-in reply: a session on success, plain wording otherwise.
async fn session_reply(req: reqwest::RequestBuilder) -> Result<Session, String> {
    let (status, body) = send(req).await?;
    if !(200..300).contains(&status) {
        return Err(auth_error_message(status, &body));
    }
    session_from_token_response(&body, crate::auth::now_unix())
}

async fn ok_reply(req: reqwest::RequestBuilder) -> Result<(), String> {
    let (status, body) = send(req).await?;
    if (200..300).contains(&status) { Ok(()) } else { Err(auth_error_message(status, &body)) }
}

pub async fn sign_in_password(email: &str, password: &str) -> Result<Session, String> {
    session_reply(post("/auth/v1/token?grant_type=password").body(json!({ "email": email, "password": password }).to_string()))
        .await
}

pub async fn sign_up(email: &str, password: &str, name: &str) -> Result<(), String> {
    let body = json!({ "email": email, "password": password, "data": { "full_name": name } });
    ok_reply(post("/auth/v1/signup").body(body.to_string())).await
}

/// Has Supabase email a password-reset link that comes back to `redirect_to`
/// with a PKCE code (see `oauth.rs`).
pub async fn request_recovery_link(email: &str, redirect_to: &str, challenge: &str) -> Result<(), String> {
    let (url, body) = finance_core::auth::recover_request(URL, email, redirect_to, challenge);
    let req = client()
        .post(url)
        .header("apikey", KEY)
        .header("Content-Type", "application/json")
        .body(body.to_string());
    ok_reply(req).await
}

pub async fn set_password(session: &Session, password: &str) -> Result<(), String> {
    let req = client()
        .put(format!("{URL}/auth/v1/user"))
        .header("apikey", KEY)
        .header("Content-Type", "application/json")
        .bearer_auth(&session.access_token)
        .body(json!({ "password": password }).to_string());
    ok_reply(req).await
}

pub async fn exchange_code(code: &str, verifier: &str) -> Result<Session, String> {
    let body = json!({ "auth_code": code, "code_verifier": verifier });
    session_reply(post("/auth/v1/token?grant_type=pkce").body(body.to_string())).await
}

/// On failure: the HTTP status, if any reply came back, and the message.
pub async fn refresh(refresh_token: &str) -> Result<Session, (Option<u16>, String)> {
    let req = post("/auth/v1/token?grant_type=refresh_token").body(json!({ "refresh_token": refresh_token }).to_string());
    let (status, body) = send(req).await.map_err(|e| (None, e))?;
    if !(200..300).contains(&status) {
        return Err((Some(status), auth_error_message(status, &body)));
    }
    session_from_token_response(&body, crate::auth::now_unix()).map_err(|e| (Some(status), e))
}

/// Ends this device's session on the server too (other devices stay signed
/// in). Best effort: signing out works offline.
pub async fn sign_out(session: &Session) {
    let _ = post("/auth/v1/logout?scope=local").bearer_auth(&session.access_token).send().await;
}

pub struct Remote {
    pub data: Option<String>,
    /// `None` when the account has no row yet.
    pub rev: Option<i64>,
}

fn rest_error(status: u16, body: &str) -> String {
    if status == 401 {
        return finance_core::auth::SESSION_ENDED.into();
    }
    let msg = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v.get("message").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_else(|| format!("the server answered {status}"));
    format!("Runway's server said: {msg}")
}

pub async fn read_data(session: &Session) -> Result<Remote, String> {
    let req = client()
        .get(format!("{URL}/rest/v1/user_data?select=rev,data"))
        .header("apikey", KEY)
        .bearer_auth(&session.access_token);
    let (status, body) = send(req).await?;
    if !(200..300).contains(&status) {
        return Err(rest_error(status, &body));
    }
    let rows: Vec<Value> = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    let Some(row) = rows.first() else {
        return Ok(Remote { data: None, rev: None });
    };
    let data = row.get("data").filter(|d| !d.is_null()).map(Value::to_string);
    Ok(Remote { data, rev: row.get("rev").and_then(Value::as_i64) })
}

/// Stores `json` over revision `rev` (`None`: the account's first row).
/// `false` if another device wrote first.
pub async fn write_data(session: &Session, json: &str, rev: Option<i64>) -> Result<bool, String> {
    let data: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let (status, body) = match rev {
        None => {
            let row = json!({ "user_id": session.user.id, "rev": 1, "data": data });
            let req = post("/rest/v1/user_data")
                .bearer_auth(&session.access_token)
                .header("Prefer", "return=minimal")
                .body(row.to_string());
            let (status, body) = send(req).await?;
            if sync_insert_lost_race(status) {
                return Ok(false);
            }
            (status, body)
        }
        Some(rev) => {
            let url = format!("{URL}/rest/v1/user_data?user_id=eq.{}&rev=eq.{rev}", session.user.id);
            let req = client()
                .patch(url)
                .header("apikey", KEY)
                .header("Content-Type", "application/json")
                .header("Prefer", "return=representation")
                .bearer_auth(&session.access_token)
                .body(json!({ "rev": rev + 1, "data": data }).to_string());
            let (status, body) = send(req).await?;
            if (200..300).contains(&status) {
                let rows: Vec<Value> = serde_json::from_str(&body).unwrap_or_default();
                return Ok(!rows.is_empty());
            }
            (status, body)
        }
    };
    if (200..300).contains(&status) { Ok(true) } else { Err(rest_error(status, &body)) }
}

/// Sends an AI request body through the Edge Function and returns the raw
/// reply (errors included) for `finance_core::ai::parse_chat_response`.
pub async fn ai_review(session: &Session, body: &str) -> Result<String, String> {
    let reply = post("/functions/v1/ai-review")
        .bearer_auth(&session.access_token)
        .timeout(Duration::from_secs(180))
        .body(body.to_string())
        .send()
        .await
        .map_err(|e| {
            if e.is_timeout() { "The AI took too long to answer. Try again.".to_string() } else { OFFLINE.to_string() }
        })?;
    reply.text().await.map_err(|e| e.to_string())
}
