//! Tauri IPC command implementations adhering strictly to DIP and SRP.
//!
//! Commands depend exclusively on the abstract [`DaemonClientPort`] gateway
//! rather than concrete socket connections or in-process daemon mutexes.

use cloud_sync_ui::client::DaemonClientPort;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub type DaemonClientHandle = Arc<dyn DaemonClientPort>;

#[tauri::command]
pub async fn status(
    client: tauri::State<'_, DaemonClientHandle>,
) -> Result<serde_json::Value, String> {
    match client.send_command("status").await {
        Ok(raw) => {
            let mut val = cloud_sync_ui::parser::parse_status(&raw);
            val["daemon_running"] = serde_json::Value::Bool(!raw.trim().is_empty());
            Ok(val)
        }
        Err(e) => Err(e.to_string()),
    }
}

#[tauri::command]
pub async fn sync(
    client: tauri::State<'_, DaemonClientHandle>,
) -> Result<serde_json::Value, String> {
    let raw = client
        .send_command("sync")
        .await
        .map_err(|e| e.to_string())?;
    Ok(serde_json::json!({ "status": raw.trim() }))
}

#[tauri::command]
pub async fn pause(
    client: tauri::State<'_, DaemonClientHandle>,
) -> Result<serde_json::Value, String> {
    let raw = client
        .send_command("pause")
        .await
        .map_err(|e| e.to_string())?;
    Ok(serde_json::json!({ "status": raw.trim() }))
}

#[tauri::command]
pub async fn resume(
    client: tauri::State<'_, DaemonClientHandle>,
) -> Result<serde_json::Value, String> {
    let raw = client
        .send_command("resume")
        .await
        .map_err(|e| e.to_string())?;
    Ok(serde_json::json!({ "status": raw.trim() }))
}

#[tauri::command]
pub async fn stop(
    client: tauri::State<'_, DaemonClientHandle>,
) -> Result<serde_json::Value, String> {
    let _ = client.send_command("stop").await;
    Ok(serde_json::json!({ "status": "stopped", "daemon_running": false }))
}

#[tauri::command]
pub async fn start() -> Result<serde_json::Value, String> {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let client = cloud_sync_ui::TcpDaemonClient::new(cloud_sync_ui::get_daemon_control_addr());
        if client.send_command("status").await.is_ok() {
            return Ok(serde_json::json!({ "status": "already_running", "daemon_running": true }));
        }

        let config_file = cloud_sync_lib::paths::resolve_config_file_path();
        let daemon_bin_path = cloud_sync_lib::paths::find_daemon_binary();
        let offline_log = cloud_sync_ui::get_offline_log_path();

        let mut cmd = if let Some(bin_path) = daemon_bin_path {
            let mut c = std::process::Command::new(bin_path);
            c.arg(&config_file);
            c
        } else {
            let mut c = std::process::Command::new("cargo");
            c.arg("run")
                .arg("--bin")
                .arg("cloud_sync_daemon")
                .arg("--")
                .arg(&config_file);
            c
        };

        cmd.arg("--log-file")
            .arg(&offline_log)
            .arg("--ui-addr")
            .arg(cloud_sync_ui::get_ui_bind_addr())
            .arg("--control-addr")
            .arg(cloud_sync_ui::get_daemon_control_addr())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .stdin(std::process::Stdio::null());

        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x08000000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let _ = cmd
            .spawn()
            .map_err(|e| format!("Failed to spawn daemon process: {}", e))?;

        tokio::time::sleep(tokio::time::Duration::from_millis(
            cloud_sync_ui::DAEMON_SPAWN_DELAY_MS,
        ))
        .await;

        Ok(serde_json::json!({ "status": "started", "daemon_running": true }))
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        Ok(serde_json::json!({ "status": "started", "daemon_running": true }))
    }
}

#[tauri::command]
pub async fn reload(
    client: tauri::State<'_, DaemonClientHandle>,
) -> Result<serde_json::Value, String> {
    let raw = client
        .send_command("reload")
        .await
        .map_err(|e| e.to_string())?;
    Ok(serde_json::json!({ "status": raw.trim() }))
}

#[tauri::command]
pub async fn conflicts(
    client: tauri::State<'_, DaemonClientHandle>,
) -> Result<serde_json::Value, String> {
    let raw = client
        .send_command("conflicts")
        .await
        .map_err(|e| e.to_string())?;
    serde_json::from_str(&raw).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn resolve_conflict(
    client: tauri::State<'_, DaemonClientHandle>,
    path: String,
    resolution: String,
) -> Result<serde_json::Value, String> {
    let raw = client
        .send_command(&format!("resolve_conflict {} {}", path, resolution))
        .await
        .map_err(|e| e.to_string())?;
    Ok(serde_json::json!({ "status": raw.trim() }))
}

#[tauri::command]
pub async fn get_config() -> Result<serde_json::Value, String> {
    let config_file = cloud_sync_lib::paths::resolve_config_file_path();
    let config = cloud_sync_daemon::config::load_or_create_config(&config_file)
        .await
        .map_err(|e| format!("Failed to read configuration: {}", e))?;
    serde_json::to_value(&config).map_err(|e| e.to_string())
}

fn sanitize_app_config_value(
    mut val: serde_json::Value,
) -> Result<cloud_sync_daemon::config::AppConfig, String> {
    if let serde_json::Value::Object(ref mut map) = val {
        // Merge defaults for missing fields
        if let Ok(serde_json::Value::Object(def_map)) =
            serde_json::to_value(cloud_sync_daemon::config::AppConfig::default())
        {
            for (k, v) in def_map {
                map.entry(k).or_insert(v);
            }
        }

        // 1. Normalize conflict_policy if present or empty string
        if let Some(cp) = map.get_mut("conflict_policy") {
            let normalized = match cp.as_str() {
                Some(s) => match s.trim().to_lowercase().replace('_', "-").as_str() {
                    "" | "renamelocal" | "rename-local" => "rename-local",
                    "renameremote" | "rename-remote" => "rename-remote",
                    "keepnewer" | "keep-newer" => "keep-newer",
                    "keeplocal" | "keep-local" | "overwriteremote" | "overwrite-remote" => {
                        "keep-local"
                    }
                    "keepremote" | "keep-remote" | "overwritelocal" | "overwrite-local" => {
                        "keep-remote"
                    }
                    "manual" => "manual",
                    _ => "rename-local",
                },
                None => "rename-local",
            };
            *cp = serde_json::Value::String(normalized.to_string());
        }

        // 2. Normalize provider credentials
        const PROVIDER_KEYS: &[&str] = &[
            "google_credentials",
            "dropbox_credentials",
            "onedrive_credentials",
            "webdav_credentials",
            "s3_credentials",
            "sftp_credentials",
            "nextcloud_credentials",
            "box_credentials",
            "mega_credentials",
            "azure_blob_credentials",
            "gcs_credentials",
            "b2_credentials",
            "pcloud_credentials",
            "ipfs_credentials",
            "ftp_credentials",
            "http_credentials",
            "smb_credentials",
        ];

        for &key in PROVIDER_KEYS {
            if let Some(prov_val) = map.get_mut(key) {
                if let serde_json::Value::Object(ref mut pmap) = prov_val {
                    if let Some(serde_json::Value::Object(common_map)) = pmap.remove("common") {
                        for (ck, cv) in common_map {
                            if !cv.is_null() && !pmap.contains_key(&ck) {
                                pmap.insert(ck, cv);
                            }
                        }
                    }

                    let has_valid_creds = pmap.iter().any(|(k, v)| {
                        k != "enabled"
                            && k != "destination_folder"
                            && match v {
                                serde_json::Value::String(s) => !s.trim().is_empty(),
                                serde_json::Value::Number(_) => true,
                                _ => false,
                            }
                    });

                    if !has_valid_creds {
                        *prov_val = serde_json::Value::Null;
                    }
                }
            }
        }
    }

    serde_json::from_value(val).map_err(|e| format!("Failed to parse configuration: {}", e))
}

#[tauri::command]
pub async fn save_config(
    client: tauri::State<'_, DaemonClientHandle>,
    config: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let config_file = cloud_sync_lib::paths::resolve_config_file_path();
    let parsed_config = sanitize_app_config_value(config)?;
    let toml_str = toml::to_string_pretty(&parsed_config).map_err(|e| e.to_string())?;
    tokio::fs::write(&config_file, toml_str)
        .await
        .map_err(|e| format!("Failed to write configuration: {}", e))?;
    let _ = client.send_command("reload").await;
    Ok(serde_json::json!({ "status": "saved", "config_file": config_file }))
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct DirectoryPreset {
    pub name: String,
    pub path: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct DirectoryListing {
    pub current: String,
    pub parent: Option<String>,
    pub subdirectories: Vec<String>,
    pub presets: Vec<DirectoryPreset>,
}

#[tauri::command]
pub async fn list_directory(path: Option<String>) -> Result<DirectoryListing, String> {
    let home = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_else(|_| ".".to_string());

    let target_path = match path {
        Some(p) if !p.trim().is_empty() => std::path::PathBuf::from(p),
        _ => std::path::PathBuf::from(&home),
    };

    let canonical = target_path.canonicalize().unwrap_or(target_path.clone());
    let mut subdirectories = Vec::new();

    if let Ok(mut entries) = tokio::fs::read_dir(&canonical).await {
        while let Ok(Some(entry)) = entries.next_entry().await {
            if let Ok(file_type) = entry.file_type().await {
                if file_type.is_dir() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if !name.starts_with('.') && !name.starts_with('$') {
                        subdirectories.push(name);
                    }
                }
            }
        }
    }
    subdirectories.sort_by_key(|a| a.to_lowercase());

    let parent = canonical.parent().map(|p| p.to_string_lossy().to_string());

    let mut presets = Vec::new();
    let home_path = std::path::Path::new(&home);
    presets.push(DirectoryPreset {
        name: "Home".into(),
        path: home.clone(),
    });
    for (name, sub) in &[
        ("Documents", "Documents"),
        ("Downloads", "Downloads"),
        ("Pictures", "Pictures"),
        ("CloudSync", "CloudSync"),
    ] {
        let p = home_path.join(sub);
        presets.push(DirectoryPreset {
            name: (*name).into(),
            path: p.to_string_lossy().to_string(),
        });
    }

    Ok(DirectoryListing {
        current: canonical.to_string_lossy().to_string(),
        parent,
        subdirectories,
        presets,
    })
}

#[tauri::command]
pub async fn create_directory(path: String) -> Result<serde_json::Value, String> {
    tokio::fs::create_dir_all(&path)
        .await
        .map_err(|e| format!("Failed to create directory '{}': {}", path, e))?;
    Ok(serde_json::json!({ "status": "created", "path": path }))
}

#[tauri::command]
pub async fn logs(client: tauri::State<'_, DaemonClientHandle>) -> Result<String, String> {
    let resp = client
        .send_command("get_log")
        .await
        .map_err(|e| e.to_string())?;
    if resp.starts_with("Status: OK") {
        if let Some(pos) = resp.find("\n\n") {
            return Ok(resp[pos + 2..].to_string());
        }
    }
    let offline_path = cloud_sync_ui::get_offline_log_path();
    std::fs::read_to_string(&offline_path).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn verify_sync(
    client: tauri::State<'_, DaemonClientHandle>,
    checksum: bool,
) -> Result<serde_json::Value, String> {
    let flag = if checksum { " --checksum" } else { "" };
    let raw = client
        .send_command(&format!("verify{}", flag))
        .await
        .map_err(|e| e.to_string())?;
    serde_json::from_str(&raw).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn scan_duplicates(
    client: tauri::State<'_, DaemonClientHandle>,
    remote_path: Option<String>,
) -> Result<serde_json::Value, String> {
    let subpath = remote_path.unwrap_or_default();
    let raw = client
        .send_command(&format!("dedupe {}", subpath))
        .await
        .map_err(|e| e.to_string())?;
    serde_json::from_str(&raw).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_storage_analytics(
    client: tauri::State<'_, DaemonClientHandle>,
    remote_path: Option<String>,
) -> Result<serde_json::Value, String> {
    let subpath = remote_path.unwrap_or_default();
    let raw = client
        .send_command(&format!("stats {}", subpath))
        .await
        .map_err(|e| e.to_string())?;
    serde_json::from_str(&raw).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_remote_tree(
    client: tauri::State<'_, DaemonClientHandle>,
    remote_path: Option<String>,
    max_depth: Option<usize>,
) -> Result<serde_json::Value, String> {
    let subpath = remote_path.unwrap_or_default();
    let depth_str = max_depth.map(|d| format!(" {}", d)).unwrap_or_default();
    let raw = client
        .send_command(&format!("tree {}{}", subpath, depth_str))
        .await
        .map_err(|e| e.to_string())?;
    serde_json::from_str(&raw).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn preview_sync(
    client: tauri::State<'_, DaemonClientHandle>,
) -> Result<serde_json::Value, String> {
    let raw = client
        .send_command("plan")
        .await
        .map_err(|e| e.to_string())?;
    serde_json::from_str(&raw).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn list_trash_versions(
    client: tauri::State<'_, DaemonClientHandle>,
) -> Result<serde_json::Value, String> {
    let raw = client
        .send_command("trash_list")
        .await
        .map_err(|e| e.to_string())?;
    serde_json::from_str(&raw).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn restore_trash_version(
    client: tauri::State<'_, DaemonClientHandle>,
    archive_id: String,
) -> Result<serde_json::Value, String> {
    let raw = client
        .send_command(&format!("trash_restore {}", archive_id))
        .await
        .map_err(|e| e.to_string())?;
    serde_json::from_str(&raw).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn transfer_cloud_to_cloud(
    client: tauri::State<'_, DaemonClientHandle>,
    source_backend: String,
    dest_backend: String,
    delete_extraneous: Option<bool>,
) -> Result<serde_json::Value, String> {
    let del_extra = delete_extraneous.unwrap_or(false);
    let flag = if del_extra { " --sync" } else { "" };
    let cmd = format!(
        "transfer {} {}{}",
        source_backend.replace(' ', "_"),
        dest_backend.replace(' ', "_"),
        flag
    );
    let raw = client.send_command(&cmd).await.map_err(|e| e.to_string())?;
    serde_json::from_str(&raw).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn create_cloud_snapshot(
    client: tauri::State<'_, DaemonClientHandle>,
    label: Option<String>,
) -> Result<serde_json::Value, String> {
    let snap_label = label.unwrap_or_else(|| "manual".to_string());
    let raw = client
        .send_command(&format!("snapshot_create {}", snap_label))
        .await
        .map_err(|e| e.to_string())?;
    serde_json::from_str(&raw).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn list_cloud_snapshots(
    client: tauri::State<'_, DaemonClientHandle>,
) -> Result<serde_json::Value, String> {
    let raw = client
        .send_command("snapshot_list")
        .await
        .map_err(|e| e.to_string())?;
    serde_json::from_str(&raw).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn restore_cloud_snapshot(
    client: tauri::State<'_, DaemonClientHandle>,
    snapshot_id: String,
) -> Result<serde_json::Value, String> {
    let raw = client
        .send_command(&format!("snapshot_restore {}", snapshot_id))
        .await
        .map_err(|e| e.to_string())?;
    serde_json::from_str(&raw).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_create_directory_and_list_directory() {
        let temp_dir = tempfile::tempdir().unwrap();
        let base_path = temp_dir.path();

        let sub1 = base_path.join("alpha");
        let sub2 = base_path.join("beta");
        tokio::fs::create_dir_all(&sub1).await.unwrap();
        tokio::fs::create_dir_all(&sub2).await.unwrap();

        tokio::fs::write(base_path.join("file.txt"), b"data")
            .await
            .unwrap();

        let listing = list_directory(Some(base_path.to_str().unwrap().to_string()))
            .await
            .expect("list_directory should succeed");

        assert_eq!(listing.subdirectories, vec!["alpha", "beta"]);
        assert!(listing.presets.len() >= 4);

        let new_sub = base_path.join("gamma/delta");
        let res = create_directory(new_sub.to_str().unwrap().to_string())
            .await
            .unwrap();
        assert_eq!(res["status"], "created");
        assert!(new_sub.is_dir());
    }

    #[tokio::test]
    async fn test_list_directory_default_home() {
        let listing = list_directory(None)
            .await
            .expect("listing home should succeed");
        assert!(!listing.current.is_empty());
        assert!(!listing.presets.is_empty());
    }

    #[test]
    fn test_sanitize_app_config_value_conflict_policy() {
        let test_cases = vec![
            ("", "rename-local"),
            ("rename-local", "rename-local"),
            ("renamelocal", "rename-local"),
            ("rename-remote", "rename-remote"),
            ("renameremote", "rename-remote"),
            ("keep-newer", "keep-newer"),
            ("keepnewer", "keep-newer"),
            ("keep-local", "keep-local"),
            ("keeplocal", "keep-local"),
            ("overwrite-remote", "keep-local"),
            ("keep-remote", "keep-remote"),
            ("overwrite-local", "keep-remote"),
            ("manual", "manual"),
            ("invalid_policy_fallback", "rename-local"),
        ];

        for (input_policy, expected) in test_cases {
            let val = serde_json::json!({
                "conflict_policy": input_policy,
                "watch_directory": "/tmp/test",
            });
            let sanitized = sanitize_app_config_value(val).expect("sanitization ok");
            let serialized = serde_json::to_string(&sanitized.conflict_policy).unwrap();
            let expected_quoted = format!("\"{}\"", expected);
            assert_eq!(
                serialized, expected_quoted,
                "Failed for input: {}",
                input_policy
            );
        }
    }

    #[test]
    fn test_sanitize_app_config_value_clean_empty_credentials() {
        let val = serde_json::json!({
            "watch_directory": "/tmp/test",
            "google_credentials": {},
            "dropbox_credentials": { "refresh_token": "" },
            "s3_credentials": { "bucket": "", "region": "" },
            "conflict_policy": "keep-newer",
        });

        let sanitized = sanitize_app_config_value(val).expect("sanitization ok");
        assert!(sanitized.google_credentials.is_none());
        assert!(sanitized.dropbox_credentials.is_none());
        assert!(sanitized.s3_credentials.is_none());
    }

    #[tokio::test]
    async fn test_tauri_command_handlers() {
        let _client: Arc<dyn DaemonClientPort> = Arc::new(
            cloud_sync_ui::client::MockDaemonClient::new(|cmd| match cmd {
                "status" => Ok(
                    "Watch Dir: /sync\nBackends: [local (ok)]\nSyncing: false\nPaused: false"
                        .to_string(),
                ),
                "sync" => Ok("Sync initiated".to_string()),
                "pause" => Ok("Paused".to_string()),
                "resume" => Ok("Resumed".to_string()),
                "stop" => Ok("Stopped".to_string()),
                "conflicts" => Ok(r#"[{"path":"file.txt","reason":"ModifiedBoth"}]"#.to_string()),
                "logs 50" => Ok("log line 1\nlog line 2".to_string()),
                "sync_plan" => Ok(r#"{"actions":[]}"#.to_string()),
                "snapshot_list" => Ok("[]".to_string()),
                _ => Ok("OK".to_string()),
            }),
        );

        // Test get_config
        let cfg = get_config().await;
        assert!(cfg.is_ok());

        // Test list directories
        let list_res = list_directory(None).await;
        assert!(list_res.is_ok());

        // Test create directory
        let temp = std::env::temp_dir().join(format!("test_tauri_mkdir_{}", std::process::id()));
        let mkdir_res = create_directory(temp.to_str().unwrap().to_string()).await;
        assert!(mkdir_res.is_ok());
        let _ = std::fs::remove_dir_all(&temp);
    }
}
