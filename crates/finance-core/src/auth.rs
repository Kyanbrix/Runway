//! Sign-in helpers shared by the Tauri shell and the UI: PKCE for OAuth,
//! Supabase URLs and replies, error wording, and what to do with a device's
//! data on its first sign-in. No network code here.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::AppData;
use sha2::{Digest, Sha256};

/// Every command returns exactly this when the session is gone, so the UI
/// can tell "sign in again" apart from other errors.
pub const SESSION_ENDED: &str = "Your sign-in has ended. Sign in again.";
pub const CANCELLED: &str = "Sign-in was cancelled.";

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct User {
    pub id: String,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    /// `email`, `google`, `facebook` or `discord`.
    #[serde(default)]
    pub provider: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Session {
    pub access_token: String,
    pub refresh_token: String,
    /// Unix seconds.
    pub expires_at: i64,
    pub user: User,
}

/// Reads Supabase Auth's token reply (password, PKCE, refresh or OTP verify).
pub fn session_from_token_response(body: &str, now_unix: i64) -> Result<Session, String> {
    let bad = || "The sign-in server sent an answer Runway couldn't read.".to_string();
    let v: Value = serde_json::from_str(body).map_err(|_| bad())?;
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).map(str::to_string);
    let access_token = text(&v, "access_token").ok_or_else(bad)?;
    let refresh_token = text(&v, "refresh_token").ok_or_else(bad)?;
    let expires_at = v
        .get("expires_at")
        .and_then(Value::as_i64)
        .or_else(|| v.get("expires_in").and_then(Value::as_i64).map(|s| now_unix + s))
        .ok_or_else(bad)?;
    let u = v.get("user").ok_or_else(bad)?;
    let meta = u.get("user_metadata").cloned().unwrap_or(Value::Null);
    let user = User {
        id: text(u, "id").ok_or_else(bad)?,
        email: text(u, "email").filter(|e| !e.is_empty()),
        name: text(&meta, "full_name").or_else(|| text(&meta, "name")).filter(|n| !n.trim().is_empty()),
        provider: u
            .get("app_metadata")
            .and_then(|m| text(m, "provider"))
            .unwrap_or_else(|| "email".into()),
    };
    Ok(Session { access_token, refresh_token, expires_at, user })
}

/// Refresh a minute early so a request never goes out with a dying token.
pub fn needs_refresh(session: &Session, now_unix: i64) -> bool {
    session.expires_at - now_unix < 60
}

pub fn pkce_verifier(random: &[u8; 32]) -> String {
    URL_SAFE_NO_PAD.encode(random)
}

pub fn pkce_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                match std::str::from_utf8(&bytes[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                    Some(b) => {
                        out.push(b);
                        i += 2;
                    }
                    None => out.push(b'%'),
                }
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn authorize_url(base: &str, provider: &str, redirect_to: &str, challenge: &str) -> String {
    format!(
        "{base}/auth/v1/authorize?provider={}&redirect_to={}&code_challenge={}&code_challenge_method=s256",
        encode(provider),
        encode(redirect_to),
        encode(challenge)
    )
}

/// URL and body asking Supabase to email a password-reset link. The link comes
/// back to `redirect_to` with a PKCE `code`, exchanged like an OAuth sign-in.
pub fn recover_request(base: &str, email: &str, redirect_to: &str, challenge: &str) -> (String, Value) {
    let url = format!("{base}/auth/v1/recover?redirect_to={}", encode(redirect_to));
    let body = serde_json::json!({
        "email": email.trim().to_lowercase(),
        "code_challenge": challenge,
        "code_challenge_method": "s256",
    });
    (url, body)
}

/// The `code` from an OAuth redirect: a request target (`/auth/callback?...`)
/// or a full URL. Supabase may put an error in the query or the fragment.
pub fn parse_callback(target: &str) -> Result<String, String> {
    let query = target.split_once(['?', '#']).map(|(_, q)| q).unwrap_or("");
    let mut code = None;
    let mut error = None;
    let mut description = None;
    for pair in query.split(['&', '#']) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let v = decode(v);
        match k {
            "code" if !v.is_empty() => code = Some(v),
            "error" => error = Some(v),
            "error_description" => description = Some(v),
            _ => {}
        }
    }
    if let Some(error) = error {
        if error == "access_denied" {
            return Err(CANCELLED.into());
        }
        return Err(format!("Sign-in failed: {}", description.unwrap_or(error)));
    }
    code.ok_or_else(|| "Sign-in failed: the browser came back without a sign-in code.".into())
}

/// Plain wording for an error reply from Supabase Auth.
pub fn auth_error_message(status: u16, body: &str) -> String {
    if status == 429 {
        return "Too many tries. Wait a minute and try again.".into();
    }
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let field = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    let code = field("error_code").or_else(|| field("code").filter(|c| !c.chars().all(|c| c.is_ascii_digit())));
    match code.as_deref() {
        Some("invalid_credentials") => return "Wrong email or password.".into(),
        Some("user_already_exists" | "email_exists") => return "That email already has an account.".into(),
        Some("email_not_confirmed") => {
            return "Confirm your email first: open the link in the email from Supabase, then sign in.".into();
        }
        Some("otp_expired") => return "That code has expired or is wrong. Ask for a new one.".into(),
        Some("weak_password") => return "Use a longer password (at least 8 characters).".into(),
        _ => {}
    }
    let msg = field("msg")
        .or_else(|| field("error_description"))
        .or_else(|| field("message"))
        .or_else(|| field("error"))
        .unwrap_or_else(|| format!("the server answered {status}"));
    format!("Sign-in failed: {msg}")
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum RefreshFailure {
    /// Supabase refused the refresh token: sign in again.
    SessionEnded,
    /// No answer (or a server error): keep the session and try later.
    Offline,
}

pub fn refresh_failure_kind(status: Option<u16>) -> RefreshFailure {
    match status {
        Some(400 | 401 | 403) => RefreshFailure::SessionEnded,
        _ => RefreshFailure::Offline,
    }
}

/// Whether a sync round must stop and ask before merging. With no base (this
/// device hasn't synced with this account yet), merging would combine both
/// sides without the user choosing to, so when both hold different data the
/// user decides: combine (`combine_chosen`) or use the account's.
pub fn must_ask_first(base_known: bool, combine_chosen: bool, local: &AppData, remote: Option<&AppData>) -> bool {
    match remote {
        Some(remote) => {
            !base_known && !combine_chosen && local.has_user_data() && remote.has_user_data() && local != remote
        }
        None => false,
    }
}

/// Inserting the account's first row conflicted: another device got there first.
pub fn sync_insert_lost_race(status: u16) -> bool {
    status == 409
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_matches_rfc7636_example() {
        assert_eq!(
            pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        assert_eq!(pkce_verifier(&[0u8; 32]).len(), 43);
    }

    #[test]
    fn authorize_url_encodes_redirect() {
        assert_eq!(
            authorize_url("https://x.supabase.co", "discord", "http://127.0.0.1:5555/auth/callback", "abc"),
            "https://x.supabase.co/auth/v1/authorize?provider=discord&redirect_to=http%3A%2F%2F127.0.0.1%3A5555%2Fauth%2Fcallback&code_challenge=abc&code_challenge_method=s256"
        );
    }

    #[test]
    fn parse_callback_reads_code_and_errors() {
        assert_eq!(parse_callback("/auth/callback?code=xyz&state=1"), Ok("xyz".into()));
        assert_eq!(parse_callback("app.runway.budget://auth/callback?code=q%2Bw"), Ok("q+w".into()));
        assert_eq!(
            parse_callback("/auth/callback?error=access_denied&error_description=User+denied"),
            Err(CANCELLED.into())
        );
        assert_eq!(
            parse_callback("/auth/callback?error=server_error&error_description=Bad+thing"),
            Err("Sign-in failed: Bad thing".into())
        );
        assert!(parse_callback("/auth/callback").unwrap_err().starts_with("Sign-in failed"));
    }

    #[test]
    fn token_response_builds_session() {
        let body = r#"{"access_token":"at","refresh_token":"rt","expires_in":3600,
            "user":{"id":"u1","email":"k@example.com","user_metadata":{"full_name":"K"},"app_metadata":{"provider":"google"}}}"#;
        let s = session_from_token_response(body, 1000).unwrap();
        assert_eq!(s.access_token, "at");
        assert_eq!(s.refresh_token, "rt");
        assert_eq!(s.expires_at, 4600);
        assert_eq!(s.user.id, "u1");
        assert_eq!(s.user.email.as_deref(), Some("k@example.com"));
        assert_eq!(s.user.name.as_deref(), Some("K"));
        assert_eq!(s.user.provider, "google");
        assert!(session_from_token_response("{}", 0).is_err());
    }

    #[test]
    fn refresh_timing() {
        let s = session_from_token_response(
            r#"{"access_token":"a","refresh_token":"r","expires_in":100,"user":{"id":"u"}}"#,
            0,
        )
        .unwrap();
        assert!(needs_refresh(&s, 100 - 59));
        assert!(!needs_refresh(&s, 100 - 61));
    }

    #[test]
    fn refresh_failure_kinds() {
        assert_eq!(refresh_failure_kind(None), RefreshFailure::Offline);
        assert_eq!(refresh_failure_kind(Some(503)), RefreshFailure::Offline);
        assert_eq!(refresh_failure_kind(Some(400)), RefreshFailure::SessionEnded);
        assert_eq!(refresh_failure_kind(Some(401)), RefreshFailure::SessionEnded);
    }

    #[test]
    fn error_wording() {
        assert_eq!(
            auth_error_message(400, r#"{"error_code":"invalid_credentials","msg":"Invalid login credentials"}"#),
            "Wrong email or password."
        );
        assert_eq!(auth_error_message(429, "{}"), "Too many tries. Wait a minute and try again.");
        assert_eq!(
            auth_error_message(400, r#"{"error_code":"email_not_confirmed"}"#),
            "Confirm your email first: open the link in the email from Supabase, then sign in."
        );
        assert_eq!(auth_error_message(422, r#"{"error_code":"user_already_exists"}"#), "That email already has an account.");
        assert_eq!(auth_error_message(500, r#"{"msg":"boom"}"#), "Sign-in failed: boom");
    }

    fn with_card(name: &str) -> crate::AppData {
        let mut data = crate::AppData::default();
        data.add_card(crate::CardInput {
            name: name.into(),
            limit: 1_000_000,
            due_day: 15,
            statement_day: None,
            apr_bps: 0,
            opening_balance: 0,
            opening_date: chrono::NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
            opening_billed: None,
        })
        .unwrap();
        data
    }

    #[test]
    fn first_sync_asks_only_when_both_sides_differ() {
        let empty = crate::AppData::default();
        let mine = with_card("Visa");
        let theirs = with_card("Amex");
        // No base yet, both hold different data: ask.
        assert!(must_ask_first(false, false, &mine, Some(&theirs)));
        // Already synced with this account, or the user chose to combine: merge.
        assert!(!must_ask_first(true, false, &mine, Some(&theirs)));
        assert!(!must_ask_first(false, true, &mine, Some(&theirs)));
        // One side empty, or both the same: nothing to choose.
        assert!(!must_ask_first(false, false, &empty, Some(&theirs)));
        assert!(!must_ask_first(false, false, &mine, Some(&empty)));
        assert!(!must_ask_first(false, false, &mine, None));
        assert!(!must_ask_first(false, false, &mine, Some(&mine.clone())));
    }

    #[test]
    fn recover_request_asks_for_a_pkce_link() {
        let (url, body) = recover_request("https://x.supabase.co", " K@Example.com ", "http://127.0.0.1:5555/auth/callback", "abc");
        assert_eq!(url, "https://x.supabase.co/auth/v1/recover?redirect_to=http%3A%2F%2F127.0.0.1%3A5555%2Fauth%2Fcallback");
        assert_eq!(body["email"], "k@example.com");
        assert_eq!(body["code_challenge"], "abc");
        assert_eq!(body["code_challenge_method"], "s256");
    }

    #[test]
    fn insert_conflict_is_lost_race() {
        assert!(sync_insert_lost_race(409));
        assert!(!sync_insert_lost_race(201));
    }
}
