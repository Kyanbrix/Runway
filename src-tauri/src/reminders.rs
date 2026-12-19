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

/// Ids of the reminders handed to Android last time, so they can be
/// cancelled one by one. (The plugin's "cancel all" crashes on Android: it
/// sends no arguments, which its Kotlin side can't read.)
#[cfg_attr(not(mobile), allow(dead_code))]
pub const SCHEDULED_FILE: &str = "reminders.json";

#[cfg_attr(not(mobile), allow(dead_code))]
pub fn read_scheduled(dir: &std::path::Path) -> Vec<i32> {
    std::fs::read_to_string(dir.join(SCHEDULED_FILE))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

#[cfg_attr(not(mobile), allow(dead_code))]
pub fn write_scheduled(dir: &std::path::Path, ids: &[i32]) -> Result<(), String> {
    let text = serde_json::to_string(ids).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(SCHEDULED_FILE), text).map_err(|e| e.to_string())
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
pub fn schedule<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    dir: &std::path::Path,
    list: Vec<ReminderIn>,
) -> Result<bool, String> {
    use tauri_plugin_notification::{NotificationExt, PermissionState, Schedule};
    let n = app.notification();
    let previous = read_scheduled(dir);
    if !previous.is_empty() {
        n.cancel(previous).map_err(|e| e.to_string())?;
        write_scheduled(dir, &[])?;
    }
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
    let ids: Vec<i32> = list.iter().map(|r| r.id).collect();
    for r in list {
        let date = time::OffsetDateTime::from_unix_timestamp(local_unix(&r.at)?).map_err(|e| e.to_string())?;
        n.builder()
            .id(r.id)
            // res/drawable/ic_stat_runway.xml, tinted with the app's green.
            .icon("ic_stat_runway")
            .icon_color("#1E6B4F")
            .title(r.title)
            // Also as the long body: without one the plugin uses an empty
            // list layout, and the expanded notification shows no text.
            .large_body(r.body.clone())
            .body(r.body)
            .schedule(Schedule::At { date, repeating: false, allow_while_idle: true })
            .show()
            .map_err(|e| e.to_string())?;
    }
    write_scheduled(dir, &ids)?;
    Ok(true)
}

#[cfg(not(mobile))]
pub fn schedule<R: tauri::Runtime>(
    _app: &tauri::AppHandle<R>,
    _dir: &std::path::Path,
    _list: Vec<ReminderIn>,
) -> Result<bool, String> {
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
    fn scheduled_ids_round_trip() {
        let dir = std::env::temp_dir().join(format!("runway-reminders-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Nothing scheduled yet.
        assert_eq!(read_scheduled(&dir), Vec::<i32>::new());
        write_scheduled(&dir, &[1201, 501]).unwrap();
        assert_eq!(read_scheduled(&dir), vec![1201, 501]);
        write_scheduled(&dir, &[]).unwrap();
        assert_eq!(read_scheduled(&dir), Vec::<i32>::new());
        // A damaged file counts as nothing scheduled.
        std::fs::write(dir.join(SCHEDULED_FILE), "not json").unwrap();
        assert_eq!(read_scheduled(&dir), Vec::<i32>::new());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn local_time_round_trips() {
        let ts = local_unix("2026-12-12T09:00:00").unwrap();
        let back = chrono::Local.timestamp_opt(ts, 0).unwrap().naive_local();
        assert_eq!(back.to_string(), "2026-12-12 09:00:00");
        assert!(local_unix("next tuesday").is_err());
    }
}
