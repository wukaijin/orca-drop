use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AppConfig {
    #[serde(default)]
    pub last_target_id: Option<String>,
    #[serde(default)]
    pub orca_bin: Option<String>,
}

pub fn default_config_path() -> Option<PathBuf> {
    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        if !local_app_data.trim().is_empty() {
            return Some(
                PathBuf::from(local_app_data)
                    .join("OrcaDrop")
                    .join("config.json"),
            );
        }
    }
    if let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        if !home.trim().is_empty() {
            return Some(
                PathBuf::from(home)
                    .join("AppData")
                    .join("Local")
                    .join("OrcaDrop")
                    .join("config.json"),
            );
        }
    }
    None
}

pub fn load_config(path: Option<&Path>) -> AppConfig {
    let target = match path {
        Some(p) => p.to_path_buf(),
        None => match default_config_path() {
            Some(p) => p,
            None => return AppConfig::default(),
        },
    };
    let Ok(raw) = fs::read_to_string(&target) else {
        return AppConfig::default();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_config(config: &AppConfig, path: Option<&Path>) -> Result<(), String> {
    let target = match path {
        Some(p) => p.to_path_buf(),
        None => {
            default_config_path().ok_or_else(|| "unable to resolve config.json path".to_string())?
        }
    };
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create config dir '{}': {}", parent.display(), e))?;
    }
    let json = serde_json::to_string_pretty(config)
        .map_err(|e| format!("failed to serialize config.json: {}", e))?;

    let tmp_path = target.with_extension(format!("json.tmp-{}", std::process::id()));
    fs::write(&tmp_path, json.as_bytes()).map_err(|e| {
        format!(
            "failed to write temp config '{}': {}",
            tmp_path.display(),
            e
        )
    })?;

    // Windows rename does not overwrite an existing file atomically in older APIs, so remove if needed.
    if target.exists() {
        let _ = fs::remove_file(&target);
    }
    if let Err(err) = fs::rename(&tmp_path, &target) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!(
            "failed to replace config '{}': {}",
            target.display(),
            err
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_defaults_when_missing_and_persists_round_trip() {
        let dir = std::env::temp_dir().join(format!("orca-drop-cfg-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let cfg_path = dir.join("config.json");

        assert_eq!(load_config(Some(&cfg_path)), AppConfig::default());

        let saved = AppConfig {
            last_target_id: Some("bot:item:Lucid:3".to_string()),
            orca_bin: Some(r"C:\orca\orca.exe".to_string()),
        };
        save_config(&saved, Some(&cfg_path)).expect("save config");
        let loaded = load_config(Some(&cfg_path));
        assert_eq!(loaded, saved);

        // Overwrite existing config cleanly
        let updated = AppConfig {
            last_target_id: Some("bot:new:Lucid".to_string()),
            orca_bin: None,
        };
        save_config(&updated, Some(&cfg_path)).expect("overwrite config");
        assert_eq!(load_config(Some(&cfg_path)), updated);

        let _ = fs::remove_dir_all(&dir);
    }
}
