//! Platform data locations. No `dirs` dependency: the rules are three lines each.

use std::path::PathBuf;

const APP_DIR: &str = "WShort";

fn env_path(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// Root for config, logs, cache and plugins.
#[must_use]
pub fn data_dir() -> PathBuf {
    if cfg!(windows) {
        env_path("APPDATA")
            .unwrap_or_else(|| PathBuf::from("."))
            .join(APP_DIR)
    } else if cfg!(target_os = "macos") {
        env_path("HOME")
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Library/Application Support")
            .join(APP_DIR)
    } else {
        env_path("XDG_DATA_HOME")
            .or_else(|| env_path("HOME").map(|h| h.join(".local/share")))
            .unwrap_or_else(|| PathBuf::from("."))
            .join(APP_DIR)
    }
}

#[must_use]
pub fn config_path() -> PathBuf {
    data_dir().join("config.toml")
}

#[must_use]
pub fn log_dir() -> PathBuf {
    data_dir().join("logs")
}

#[must_use]
pub fn plugins_dir() -> PathBuf {
    data_dir().join("plugins")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_nested_under_the_app_dir() {
        let root = data_dir();
        assert!(root.ends_with(APP_DIR));
        assert!(config_path().starts_with(&root));
        assert!(log_dir().starts_with(&root));
    }
}
