//! This device's sign-in: the Supabase session in `session.json`, kept fresh,
//! and `data-owner.json`, which records whose data is on this device.

use std::path::Path;

use finance_core::auth::{RefreshFailure, SESSION_ENDED, Session, needs_refresh, refresh_failure_kind};
use finance_core::persist;

use crate::files::{remove_if_present, write_private};
use crate::supabase;

pub const SESSION_FILE: &str = "session.json";
/// The account whose data is on this device. Kept when a session ends on its
/// own, so signing back in as the same account resumes without asking.
pub const OWNER_FILE: &str = "data-owner.json";
/// The last shared version this device saw, for merging.
pub const BASE_FILE: &str = "sync-base.json";

pub fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn load(dir: &Path) -> Option<Session> {
    let text = std::fs::read_to_string(dir.join(SESSION_FILE)).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn save(dir: &Path, session: &Session) -> Result<(), String> {
    let json = serde_json::to_string_pretty(session).map_err(|e| e.to_string())?;
    write_private(dir, SESSION_FILE, &json)
}

pub fn clear(dir: &Path) -> Result<(), String> {
    remove_if_present(&dir.join(SESSION_FILE))
}

/// The session to call Supabase with, refreshed when it's about to expire.
/// Without a network the stale session is returned (the call that follows
/// reports the connection problem); only Supabase refusing the refresh token
/// ends the session. 
pub async fn current(dir: &Path) -> Result<Session, String> {
    let session = load(dir).ok_or(SESSION_ENDED)?;
    if !needs_refresh(&session, now_unix()) {
        return Ok(session);
    }
    match supabase::refresh(&session.refresh_token).await {
        Ok(fresh) => {
            save(dir, &fresh)?;
            Ok(fresh)
        }
        Err((status, _)) => match refresh_failure_kind(status) {
            RefreshFailure::SessionEnded => {
                clear(dir)?;
                Err(SESSION_ENDED.into())
            }
            RefreshFailure::Offline => Ok(session),
        },
    }
}

/// Records `user_id` as the owner of this device's data. If another account's
/// data is here, it is removed first (it lives on in that account), so one
/// account's data never ends up in another's. Returns whether it removed any.
pub fn claim(dir: &Path, user_id: &str) -> Result<bool, String> {
    let owner = std::fs::read_to_string(dir.join(OWNER_FILE)).ok();
    let owner = owner.as_deref().map(str::trim);
    if owner == Some(user_id) {
        return Ok(false);
    }
    let wiped = owner.is_some();
    if wiped {
        persist::remove_all(dir)?;
        remove_if_present(&dir.join(BASE_FILE))?;
    }
    write_private(dir, OWNER_FILE, user_id)?;
    Ok(wiped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use finance_core::auth::{Session, User};
    use finance_core::{AppData, persist};
    use std::path::PathBuf;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("runway-auth-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn session(id: &str) -> Session {
        Session {
            access_token: "at".into(),
            refresh_token: "rt".into(),
            expires_at: 10,
            user: User { id: id.into(), email: Some("k@example.com".into()), name: None, provider: "email".into() },
        }
    }

    #[test]
    fn claim_wipes_only_for_a_different_owner() {
        let dir = temp_dir("claim");
        let json = serde_json::to_string(&AppData::default()).unwrap();
        persist::save(&dir, &json).unwrap();
        std::fs::write(dir.join(BASE_FILE), "{}").unwrap();

        assert!(!claim(&dir, "a").unwrap());
        assert!(persist::data_path(&dir).exists());
        assert!(!claim(&dir, "a").unwrap());
        assert!(persist::data_path(&dir).exists());
        assert!(dir.join(BASE_FILE).exists());

        assert!(claim(&dir, "b").unwrap());
        assert!(!persist::data_path(&dir).exists());
        assert!(!dir.join(BASE_FILE).exists());
        assert_eq!(std::fs::read_to_string(dir.join(OWNER_FILE)).unwrap().trim(), "b");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn session_round_trip_and_clear() {
        let dir = temp_dir("session");
        assert_eq!(load(&dir), None);
        save(&dir, &session("u")).unwrap();
        assert_eq!(load(&dir), Some(session("u")));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join(SESSION_FILE)).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        clear(&dir).unwrap();
        assert_eq!(load(&dir), None);
        clear(&dir).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
