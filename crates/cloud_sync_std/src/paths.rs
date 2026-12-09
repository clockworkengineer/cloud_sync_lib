//! Path resolution and filesystem helpers for Cloud Sync.

use std::path::{Path, PathBuf};

pub const DEFAULT_CONFIG_FILE: &str = "config.toml";
pub const PRIVATE_CONFIG_FILE: &str = "private_config.toml";

/// Expands a leading tilde (`~`, `~/`, `~\`) to the user's home directory.
pub fn expand_path<P: AsRef<Path>>(path: P) -> PathBuf {
    let p = path.as_ref();
    let p_str = p.to_string_lossy();
    if p_str == "~" || p_str.starts_with("~/") || p_str.starts_with(r"~\") {
        let home_dir = std::env::var("USERPROFILE")
            .or_else(|_| std::env::var("HOME"))
            .map(PathBuf::from)
            .unwrap_or_else(|_| std::env::temp_dir());
        if p_str == "~" {
            home_dir
        } else {
            home_dir.join(&p_str[2..])
        }
    } else {
        p.to_path_buf()
    }
}

/// Helper to resolve the best available config file path.
pub fn resolve_config_file_path() -> String {
    if let Ok(path) = std::env::var("CLOUDSYNC_CONFIG_PATH") {
        if Path::new(&path).exists() {
            return path;
        }
    }
    if Path::new(PRIVATE_CONFIG_FILE).exists() {
        return PRIVATE_CONFIG_FILE.to_string();
    }
    if Path::new(DEFAULT_CONFIG_FILE).exists() {
        return DEFAULT_CONFIG_FILE.to_string();
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        let p1 = PathBuf::from(&appdata)
            .join("com.cloudsync.app")
            .join("config.toml");
        if p1.exists() {
            return p1.to_string_lossy().to_string();
        }
        let p2 = PathBuf::from(&appdata)
            .join("CloudSync")
            .join("config.toml");
        if p2.exists() {
            return p2.to_string_lossy().to_string();
        }
    }
    if let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        let p = PathBuf::from(home)
            .join(".config")
            .join("cloud_sync")
            .join("config.toml");
        if p.exists() {
            return p.to_string_lossy().to_string();
        }
    }
    DEFAULT_CONFIG_FILE.to_string()
}

/// Helper to determine active configured log file path when daemon is offline.
pub fn get_offline_log_path() -> String {
    if let Ok(path) = std::env::var("CLOUDSYNC_LOG_PATH") {
        if Path::new(&path).exists() {
            return path;
        }
    }

    let cfg_path = resolve_config_file_path();
    let cfg_parent = Path::new(&cfg_path).parent();

    if let Ok(content) = std::fs::read_to_string(&cfg_path) {
        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("log_file") {
                if let Some(val) = trimmed.split('=').nth(1) {
                    let val = val.trim().trim_matches('"').trim_matches('\'');
                    if !val.is_empty() {
                        let path = PathBuf::from(val);
                        if path.is_absolute() && path.exists() {
                            return path.to_string_lossy().to_string();
                        }
                        if let Some(parent) = cfg_parent {
                            if !parent.as_os_str().is_empty() {
                                let joined = parent.join(&path);
                                if joined.exists() {
                                    return joined.to_string_lossy().to_string();
                                }
                            }
                        }
                        if path.exists() {
                            return path.to_string_lossy().to_string();
                        }
                    }
                }
            }
        }
    }

    let mut candidates = Vec::new();
    if let Some(parent) = cfg_parent {
        if !parent.as_os_str().is_empty() {
            candidates.push(parent.join("daemon.log"));
        }
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        candidates.push(
            PathBuf::from(&appdata)
                .join("com.cloudsync.app")
                .join("daemon.log"),
        );
        candidates.push(PathBuf::from(&appdata).join("CloudSync").join("daemon.log"));
        candidates.push(
            PathBuf::from(&appdata)
                .join("CloudSync")
                .join("logs")
                .join("daemon.log"),
        );
    }
    candidates.push(PathBuf::from("daemon.log"));
    if let Ok(temp) = std::env::var("TEMP") {
        candidates.push(PathBuf::from(temp).join("daemon.log"));
    }

    for c in &candidates {
        if c.exists() {
            return c.to_string_lossy().to_string();
        }
    }

    candidates
        .into_iter()
        .next()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| "daemon.log".to_string())
}

/// Discovers the compiled daemon executable across target/installed paths.
pub fn find_daemon_binary() -> Option<PathBuf> {
    let daemon_exe_name = if cfg!(target_os = "windows") {
        "cloud_sync_daemon.exe"
    } else {
        "cloud_sync_daemon"
    };

    if let Ok(current_exe) = std::env::current_exe() {
        if let Some(parent) = current_exe.parent() {
            let path = parent.join(daemon_exe_name);
            if path.exists() {
                return Some(path);
            }
        }
    }
    let direct_path = Path::new(daemon_exe_name);
    if direct_path.exists() {
        return Some(direct_path.to_path_buf());
    }
    let release_candidate = Path::new("target").join("release").join(daemon_exe_name);
    if release_candidate.exists() {
        return Some(release_candidate);
    }
    let debug_candidate = Path::new("target").join("debug").join(daemon_exe_name);
    if debug_candidate.exists() {
        return Some(debug_candidate);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_expand_path() {
        let plain = PathBuf::from("plain/path");
        assert_eq!(expand_path(&plain), plain);

        let tilde_exact = PathBuf::from("~");
        let expanded_exact = expand_path(&tilde_exact);
        assert_ne!(expanded_exact, tilde_exact);

        let tilde_sub = PathBuf::from("~/documents/file.txt");
        let expanded_sub = expand_path(&tilde_sub);
        assert_ne!(expanded_sub, tilde_sub);

        let tilde_win = PathBuf::from(r"~\documents\file.txt");
        let expanded_win = expand_path(&tilde_win);
        assert_ne!(expanded_win, tilde_win);
    }

    #[test]
    fn test_resolve_config_file_path() {
        let path = resolve_config_file_path();
        assert!(!path.is_empty());

        std::env::set_var("CLOUDSYNC_CONFIG_PATH", "Cargo.toml");
        assert_eq!(resolve_config_file_path(), "Cargo.toml");
        std::env::remove_var("CLOUDSYNC_CONFIG_PATH");
    }

    #[test]
    fn test_get_offline_log_path() {
        std::env::set_var("CLOUDSYNC_LOG_PATH", "Cargo.toml");
        assert_eq!(get_offline_log_path(), "Cargo.toml");
        std::env::remove_var("CLOUDSYNC_LOG_PATH");

        let log = get_offline_log_path();
        assert!(!log.is_empty());

        // Test with custom config file containing log_file
        let temp = std::env::temp_dir().join(format!("test_cfg_{}.toml", std::process::id()));
        let custom_log =
            std::env::temp_dir().join(format!("test_custom_{}.log", std::process::id()));
        let _ = std::fs::write(&custom_log, "log");
        let content = format!("log_file = \"{}\"\n", custom_log.display());
        let _ = std::fs::write(&temp, content);

        std::env::set_var("CLOUDSYNC_CONFIG_PATH", &temp);
        let resolved_log = get_offline_log_path();
        assert_eq!(resolved_log, custom_log.to_string_lossy());
        std::env::remove_var("CLOUDSYNC_CONFIG_PATH");
        let _ = std::fs::remove_file(&temp);
        let _ = std::fs::remove_file(&custom_log);
    }

    #[test]
    fn test_resolve_config_file_path_branches() {
        // Non-existent CLOUDSYNC_CONFIG_PATH
        std::env::set_var("CLOUDSYNC_CONFIG_PATH", "non_existent_file_xyz_123.toml");
        let res = resolve_config_file_path();
        assert_ne!(res, "non_existent_file_xyz_123.toml");
        std::env::remove_var("CLOUDSYNC_CONFIG_PATH");
    }

    #[test]
    fn test_find_daemon_binary() {
        let _ = find_daemon_binary();
    }
}
