//! File storage used by the desktop shell: one JSON file plus a rolling backup,
//! written atomically so a crash mid-save can't corrupt the data.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::model::AppData;

pub const DATA_FILE: &str = "runway-data.json";
pub const BACKUP_FILE: &str = "runway-data.backup.json";

pub fn data_path(dir: &Path) -> PathBuf {
    dir.join(DATA_FILE)
}

fn parse(text: &str) -> Option<AppData> {
    serde_json::from_str::<AppData>(text)
        .ok()
        .map(AppData::normalize)
}

/// Loads saved data, falling back to the backup if the main file is unreadable.
/// Returns `Ok(None)` on first run.
pub fn load(dir: &Path) -> Result<Option<AppData>, String> {
    let main = data_path(dir);
    let backup = dir.join(BACKUP_FILE);
    for path in [&main, &backup] {
        match fs::read_to_string(path) {
            Ok(text) => {
                if let Some(data) = parse(&text) {
                    return Ok(Some(data));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("Couldn't read {}: {e}", path.display())),
        }
    }
    if main.exists() {
        return Err(format!(
            "{} is damaged and no usable backup was found.",
            main.display()
        ));
    }
    Ok(None)
}

/// Validates and saves data. The previous good file becomes the backup.
pub fn save(dir: &Path, json: &str) -> Result<(), String> {
    serde_json::from_str::<AppData>(json)
        .map_err(|e| format!("Refusing to save invalid data: {e}"))?;
    fs::create_dir_all(dir).map_err(|e| format!("Couldn't create {}: {e}", dir.display()))?;
    let main = data_path(dir);
    let tmp = dir.join(format!("{DATA_FILE}.tmp"));
    {
        let mut f =
            fs::File::create(&tmp).map_err(|e| format!("Couldn't write {}: {e}", tmp.display()))?;
        f.write_all(json.as_bytes())
            .map_err(|e| format!("Couldn't write {}: {e}", tmp.display()))?;
        f.sync_all()
            .map_err(|e| format!("Couldn't flush {}: {e}", tmp.display()))?;
    }
    if main.exists() {
        // Only keep a backup that is itself valid.
        if fs::read_to_string(&main)
            .ok()
            .and_then(|t| parse(&t))
            .is_some()
        {
            fs::copy(&main, dir.join(BACKUP_FILE))
                .map_err(|e| format!("Couldn't back up data: {e}"))?;
        }
    }
    fs::rename(&tmp, &main).map_err(|e| format!("Couldn't replace {}: {e}", main.display()))?;
    Ok(())
}

/// Deletes the data file and its backup (signing out). Missing files are fine.
pub fn remove_all(dir: &Path) -> Result<(), String> {
    for path in [data_path(dir), dir.join(BACKUP_FILE)] {
        match fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("runway-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn first_run_is_empty() {
        let dir = temp_dir("empty");
        assert_eq!(load(&dir), Ok(None));
    }

    #[test]
    fn save_then_load() {
        let dir = temp_dir("roundtrip");
        let mut data = AppData::default();
        data.settings.salary = 123;
        save(&dir, &serde_json::to_string(&data).unwrap()).unwrap();
        assert_eq!(load(&dir).unwrap().unwrap().settings.salary, 123);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_invalid_json() {
        let dir = temp_dir("invalid");
        assert!(save(&dir, "{\"nope\":1}").is_err());
        assert!(!data_path(&dir).exists());
    }

    #[test]
    fn falls_back_to_backup_when_main_is_damaged() {
        let dir = temp_dir("backup");
        let mut data = AppData::default();
        data.settings.salary = 1;
        save(&dir, &serde_json::to_string(&data).unwrap()).unwrap();
        data.settings.salary = 2;
        save(&dir, &serde_json::to_string(&data).unwrap()).unwrap();
        fs::write(data_path(&dir), "garbage").unwrap();
        assert_eq!(load(&dir).unwrap().unwrap().settings.salary, 1);
        fs::remove_file(dir.join(BACKUP_FILE)).unwrap();
        assert!(load(&dir).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn remove_all_deletes_data_and_backup() {
        let dir = temp_dir("remove-all");
        let json = serde_json::to_string(&AppData::default()).unwrap();
        save(&dir, &json).unwrap();
        save(&dir, &json).unwrap();
        assert!(dir.join(BACKUP_FILE).exists());
        remove_all(&dir).unwrap();
        assert!(!data_path(&dir).exists());
        assert!(!dir.join(BACKUP_FILE).exists());
        remove_all(&dir).unwrap();
        let _ = fs::remove_dir_all(&dir);
    }
}
