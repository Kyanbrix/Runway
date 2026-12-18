//! Tauri shell for Runway. The UI is the Dioxus app in `../ui`; this side owns
//! the window and saving data to the user's app-data folder.

use std::path::PathBuf;

use finance_core::persist;
use tauri::Manager;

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

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            load_data,
            save_data,
            data_location
        ])
        .run(tauri::generate_context!())
        .expect("error while running Runway");
}
