//! Phone reminders before subscriptions renew. The UI works out which ones
//! (`finance_core` `subscription_reminders`); this schedules them with
//! Android, which delivers them even while Runway is closed. Desktop has none.

use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[cfg_attr(not(mobile), allow(dead_code))]
pub struct ReminderIn {
    pub id: i32,
    /// Local wall-clock time, as `2026-12-12T09:00:00`.
    pub at: String,
    pub title: String,
    pub body: String,
}

/// Unix time of a local wall-clock time.
#[cfg_attr(not(mobile), allow(dead_code))]
pub fn local_unix(at: &str) -> Result<i64, String> {
    use chrono::TimeZone;
    let naive = chrono::NaiveDateTime::parse_from_str(at, "%Y-%m-%dT%H:%M:%S").map_err(|e| e.to_string())?;
    chrono::Local
        .from_local_datetime(&naive)
        .earliest()
        .map(|d| d.timestamp())
        .ok_or_else(|| format!("{at} doesn't exist in this time zone."))
}

/// Replaces every scheduled reminder with `list`. Asks for permission to
/// notify the first time there is something to schedule. `Ok(false)` when the
/// user said no.
#[cfg(mobile)]
pub fn schedule<R: tauri::Runtime>(app: &tauri::AppHandle<R>, list: Vec<ReminderIn>) -> Result<bool, String> {
    use tauri_plugin_notification::{NotificationExt, PermissionState, Schedule};
    let n = app.notification();
    n.cancel_all().map_err(|e| e.to_string())?;
    if list.is_empty() {
        return Ok(true);
    }
    let mut state = n.permission_state().map_err(|e| e.to_string())?;
    if state != PermissionState::Granted {
        state = n.request_permission().map_err(|e| e.to_string())?;
    }
    if state != PermissionState::Granted {
        return Ok(false);
    }
    for r in list {
        let date = time::OffsetDateTime::from_unix_timestamp(local_unix(&r.at)?).map_err(|e| e.to_string())?;
        n.builder()
            .id(r.id)
            // res/drawable/ic_stat_runway.xml, tinted with the app's green.
            .icon("ic_stat_runway")
            .icon_color("#1E6B4F")
            .title(r.title)
            .body(r.body)
            .schedule(Schedule::At { date, repeating: false, allow_while_idle: true })
            .show()
            .map_err(|e| e.to_string())?;
    }
    Ok(true)
}

#[cfg(not(mobile))]
pub fn schedule<R: tauri::Runtime>(_app: &tauri::AppHandle<R>, _list: Vec<ReminderIn>) -> Result<bool, String> {
    Ok(false)
}

/// Tapping a reminder opens Subscriptions. Set before the page may be ready,
/// so the UI also checks `__runwayOpenPage` when it starts.
#[cfg(mobile)]
pub fn route_taps<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    use tauri::Manager;
    use tauri_plugin_notification::NotificationExt;
    let handle = app.clone();
    let _ = app.notification().on_action(move |action| {
        if action.action_id() != "tap" {
            return;
        }
        if let Some(window) = handle.get_webview_window("main") {
            let _ = window.eval(
                "window.__runwayOpenPage = 'subscriptions'; if (window.runwayOpenPage) window.runwayOpenPage('subscriptions');",
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn local_time_round_trips() {
        let ts = local_unix("2026-12-12T09:00:00").unwrap();
        let back = chrono::Local.timestamp_opt(ts, 0).unwrap().naive_local();
        assert_eq!(back.to_string(), "2026-12-12 09:00:00");
        assert!(local_unix("next tuesday").is_err());
    }
}
