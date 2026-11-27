//! Axum HTTP endpoint handlers routing to the daemon TCP control socket.

use axum::{
    extract::State,
    response::{Html, IntoResponse},
    Json,
};
use serde_json::json;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

use crate::client::DaemonClientPort;
use crate::parser::parse_status;
use crate::{DAEMON_SPAWN_DELAY_MS, DEFAULT_CONFIG_FILE, PRIVATE_CONFIG_FILE};

/// Serves the static HTML user interface dashboard.
pub async fn serve_index() -> Html<&'static str> {
    Html(include_str!("index.html"))
}

/// Helper function to transmit a control command to the daemon via local TCP socket.
///
/// # Arguments
/// * `cmd` - The command string to transmit.
///
/// # Returns
/// The raw response string returned by the daemon.
pub async fn send_daemon_cmd(cmd: &str) -> Result<String, std::io::Error> {
    let client = crate::TcpDaemonClient::new(crate::get_daemon_control_addr());
    client.send_command(cmd).await.map_err(|e| match e {
        crate::DaemonClientError::Io(err) => err,
        other => std::io::Error::other(other.to_string()),
    })
}

/// Helper to resolve the best available config file path.
pub fn resolve_config_file_path() -> String {
    if let Ok(path) = std::env::var("CLOUDSYNC_CONFIG_PATH") {
        if std::path::Path::new(&path).exists() {
            return path;
        }
    }
    if std::path::Path::new(PRIVATE_CONFIG_FILE).exists() {
        return PRIVATE_CONFIG_FILE.to_string();
    }
    if std::path::Path::new(DEFAULT_CONFIG_FILE).exists() {
        return DEFAULT_CONFIG_FILE.to_string();
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        let p1 = std::path::PathBuf::from(&appdata).join("com.cloudsync.app").join("config.toml");
        if p1.exists() {
            return p1.to_string_lossy().to_string();
        }
        let p2 = std::path::PathBuf::from(&appdata).join("CloudSync").join("config.toml");
        if p2.exists() {
            return p2.to_string_lossy().to_string();
        }
    }
    if let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        let p = std::path::PathBuf::from(home).join(".config").join("cloud_sync").join("config.toml");
        if p.exists() {
            return p.to_string_lossy().to_string();
        }
    }
    DEFAULT_CONFIG_FILE.to_string()
}

/// Helper to determine active configured log file path when daemon is offline.
pub fn get_offline_log_path() -> String {
    if let Ok(path) = std::env::var("CLOUDSYNC_LOG_PATH") {
        if std::path::Path::new(&path).exists() {
            return path;
        }
    }

    let config_file = resolve_config_file_path();
    let cfg_path = std::path::Path::new(&config_file);
    let cfg_parent = cfg_path.parent();

    if let Ok(content) = std::fs::read_to_string(&config_file) {
        for line in content.lines() {
            let line = line.trim();
            if line.starts_with("log_file") {
                if let Some((_, val)) = line.split_once('=') {
                    let val = val.trim().trim_matches('"').trim_matches('\'');
                    if !val.is_empty() {
                        let path = std::path::PathBuf::from(val);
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
        candidates.push(std::path::PathBuf::from(&appdata).join("com.cloudsync.app").join("daemon.log"));
        candidates.push(std::path::PathBuf::from(&appdata).join("CloudSync").join("daemon.log"));
        candidates.push(std::path::PathBuf::from(&appdata).join("CloudSync").join("logs").join("daemon.log"));
    }
    candidates.push(std::path::PathBuf::from("daemon.log"));
    if let Ok(temp) = std::env::var("TEMP") {
        candidates.push(std::path::PathBuf::from(temp).join("daemon.log"));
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

/// HTTP Endpoint: Returns the current status of the daemon.
pub async fn api_status(State(client): State<Arc<dyn DaemonClientPort>>) -> impl IntoResponse {
    match client.send_command("status").await {
        Ok(raw) => {
            let mut val = parse_status(&raw);
            val["daemon_running"] = serde_json::Value::Bool(true);
            Json(val).into_response()
        }
        Err(_) => Json(json!({
            "paused": false,
            "watch_directory": "-",
            "config_file": "-",
            "active_backends": [],
            "failed_backends": [],
            "simulated_backends": [],
            "backend_details": [],
            "syncing": false,
            "daemon_running": false,
            "web_ui_address": "-",
            "log_file": get_offline_log_path(),
        }))
        .into_response(),
    }
}

/// HTTP Endpoint: Serves the active daemon log file as plain text.
pub async fn api_logs(State(client): State<Arc<dyn DaemonClientPort>>) -> impl IntoResponse {
    if let Ok(resp) = client.send_command("get_log").await {
        if resp.starts_with("Status: OK") {
            if let Some(pos) = resp.find("\n\n") {
                let body = &resp[pos + 2..];
                return (
                    [(
                        axum::http::header::CONTENT_TYPE,
                        "text/plain; charset=utf-8",
                    )],
                    body.to_string(),
                )
                    .into_response();
            }
        }
    }

    let offline_path = get_offline_log_path();
    match tokio::fs::read_to_string(&offline_path).await {
        Ok(content) => (
            [(
                axum::http::header::CONTENT_TYPE,
                "text/plain; charset=utf-8",
            )],
            content,
        )
            .into_response(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (
            [(
                axum::http::header::CONTENT_TYPE,
                "text/plain; charset=utf-8",
            )],
            "(No logs recorded yet. The cloud sync daemon has not generated any log output.)".to_string(),
        )
            .into_response(),
        Err(e) => (
            [(
                axum::http::header::CONTENT_TYPE,
                "text/plain; charset=utf-8",
            )],
            format!(
                "(Daemon is offline and could not read local log file '{}': {})",
                offline_path, e
            ),
        )
            .into_response(),
    }
}

/// HTTP Endpoint: Spawns the background daemon as a detached process if not running.
pub async fn api_start() -> impl IntoResponse {
    let config_file = resolve_config_file_path();
    let offline_log = get_offline_log_path();

    println!("Starting cloud_sync_daemon with config: {}", config_file);

    let daemon_exe_name = if cfg!(target_os = "windows") {
        "cloud_sync_daemon.exe"
    } else {
        "cloud_sync_daemon"
    };

    let mut daemon_bin_path = None;
    if let Ok(current_exe) = std::env::current_exe() {
        if let Some(parent) = current_exe.parent() {
            let path = parent.join(daemon_exe_name);
            if path.exists() {
                daemon_bin_path = Some(path);
            }
        }
    }
    if daemon_bin_path.is_none() {
        let path = std::path::Path::new(daemon_exe_name);
        if path.exists() {
            daemon_bin_path = Some(path.to_path_buf());
        }
    }
    if daemon_bin_path.is_none() {
        let candidate = std::path::Path::new("target")
            .join("debug")
            .join(daemon_exe_name);
        if candidate.exists() {
            daemon_bin_path = Some(candidate);
        }
    }
    if daemon_bin_path.is_none() {
        let candidate = std::path::Path::new("target")
            .join("release")
            .join(daemon_exe_name);
        if candidate.exists() {
            daemon_bin_path = Some(candidate);
        }
    }

    let mut cmd = if let Some(bin_path) = daemon_bin_path {
        println!("Spawning daemon binary: {:?}", bin_path);
        let mut c = tokio::process::Command::new(bin_path);
        c.arg(&config_file);
        c
    } else {
        println!("Spawning daemon via cargo run");
        let mut c = tokio::process::Command::new("cargo");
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
        .arg(crate::get_ui_bind_addr())
        .arg("--control-addr")
        .arg(crate::get_daemon_control_addr())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .stdin(Stdio::null());

    #[cfg(target_os = "windows")]
    {
        cmd.creation_flags(0x08000000);
    }

    match cmd.spawn() {
        Ok(_) => {
            // Give it some time to build (if needed) and bind to its TCP socket
            tokio::time::sleep(Duration::from_millis(DAEMON_SPAWN_DELAY_MS)).await;
            Json(json!({ "status": "Daemon started successfully" })).into_response()
        }
        Err(e) => (
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Failed to spawn daemon: {}", e) })),
        )
            .into_response(),
    }
}

/// HTTP Endpoint: Commands the daemon to pause synchronization operations.
pub async fn api_pause(State(client): State<Arc<dyn DaemonClientPort>>) -> impl IntoResponse {
    match client.send_command("pause").await {
        Ok(raw) => Json(json!({ "status": raw.trim() })).into_response(),
        Err(e) => (
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Could not connect to daemon socket: {}", e) })),
        )
            .into_response(),
    }
}

/// HTTP Endpoint: Commands the daemon to resume synchronization operations.
pub async fn api_resume(State(client): State<Arc<dyn DaemonClientPort>>) -> impl IntoResponse {
    match client.send_command("resume").await {
        Ok(raw) => Json(json!({ "status": raw.trim() })).into_response(),
        Err(e) => (
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Could not connect to daemon socket: {}", e) })),
        )
            .into_response(),
    }
}

/// HTTP Endpoint: Triggers a manual full synchronization across all enabled backends.
pub async fn api_sync(State(client): State<Arc<dyn DaemonClientPort>>) -> impl IntoResponse {
    match client.send_command("sync").await {
        Ok(raw) => Json(json!({ "status": raw.trim() })).into_response(),
        Err(e) => (
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Could not connect to daemon socket: {}", e) })),
        )
            .into_response(),
    }
}

/// HTTP Endpoint: Reloads the daemon configuration.
pub async fn api_reload(State(client): State<Arc<dyn DaemonClientPort>>) -> impl IntoResponse {
    match client.send_command("reload").await {
        Ok(raw) => {
            let trimmed = raw.trim();
            if trimmed.starts_with("Error:") {
                Json(json!({ "error": trimmed })).into_response()
            } else {
                Json(json!({ "status": trimmed })).into_response()
            }
        }
        Err(e) => (
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Could not connect to daemon socket: {}", e) })),
        )
            .into_response(),
    }
}

/// HTTP Endpoint: Requests the daemon to stop executing and terminate gracefully.
pub async fn api_stop(State(client): State<Arc<dyn DaemonClientPort>>) -> impl IntoResponse {
    match client.send_command("stop").await {
        Ok(raw) => Json(json!({ "status": raw.trim() })).into_response(),
        Err(e) => (
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Could not connect to daemon socket: {}", e) })),
        )
            .into_response(),
    }
}

#[derive(serde::Deserialize)]
pub struct ClearRequest {
    pub provider: String,
}

/// HTTP Endpoint: Clears a provider's remote destination.
pub async fn api_clear(
    State(client): State<Arc<dyn DaemonClientPort>>,
    Json(payload): axum::Json<ClearRequest>,
) -> impl IntoResponse {
    let cmd = format!("clear {}", payload.provider);
    match client.send_command(&cmd).await {
        Ok(raw) => {
            let trimmed = raw.trim();
            if trimmed.starts_with("Error:") {
                Json(json!({ "error": trimmed })).into_response()
            } else {
                Json(json!({ "status": trimmed })).into_response()
            }
        }
        Err(e) => (
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Could not connect to daemon socket: {}", e) })),
        )
            .into_response(),
    }
}

#[derive(serde::Deserialize)]
pub struct ResolveConflictRequest {
    pub rel_path: String,
    pub resolution: String,
}

/// HTTP Endpoint: Lists all pending conflicts from the daemon.
pub async fn api_conflicts(State(client): State<Arc<dyn DaemonClientPort>>) -> impl IntoResponse {
    match client.send_command("conflicts").await {
        Ok(raw) => {
            let trimmed = raw.trim();
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
                Json(val).into_response()
            } else {
                Json(json!([])).into_response()
            }
        }
        Err(_) => Json(json!([])).into_response(),
    }
}

/// HTTP Endpoint: Resolves a conflict with a specific choice (use_local, use_remote, keep_both, skip).
pub async fn api_resolve_conflict(
    State(client): State<Arc<dyn DaemonClientPort>>,
    Json(payload): axum::Json<ResolveConflictRequest>,
) -> impl IntoResponse {
    let cmd = format!(
        "resolve_conflict {} {}",
        payload.rel_path, payload.resolution
    );
    match client.send_command(&cmd).await {
        Ok(raw) => {
            let trimmed = raw.trim();
            if trimmed.starts_with("Error:") {
                Json(json!({ "error": trimmed })).into_response()
            } else {
                Json(json!({ "status": trimmed })).into_response()
            }
        }
        Err(e) => (
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Could not connect to daemon socket: {}", e) })),
        )
            .into_response(),
    }
}

fn constrain_stream<S>(stream: S) -> S
where
    S: futures_util::stream::Stream<Item = Result<axum::response::sse::Event, std::io::Error>>,
{
    stream
}

/// HTTP Endpoint: Exposes the Server-Sent Events stream from the daemon.
pub async fn api_events() -> impl IntoResponse {
    let stream = constrain_stream(async_stream::try_stream! {
        let mut tcp_stream = TcpStream::connect(crate::get_daemon_control_addr()).await?;
        tcp_stream.write_all(b"subscribe\n").await?;
        tcp_stream.flush().await?;

        let (reader, mut writer) = tcp_stream.into_split();
        let mut reader = BufReader::new(reader);
        let mut line = String::new();

        loop {
            tokio::select! {
                read_res = reader.read_line(&mut line) => {
                    match read_res {
                        Ok(0) => break,
                        Ok(_) => {
                            let trimmed = line.trim();
                            if !trimmed.starts_with("Status:") {
                                yield axum::response::sse::Event::default().data(trimmed);
                            }
                            line.clear();
                        }
                        Err(_) => break,
                    }
                }
                _ = tokio::time::sleep(Duration::from_secs(30)) => {
                    if writer.write_all(b"\n").await.is_err() {
                        break;
                    }
                }
            }
        }
    });

    axum::response::sse::Sse::new(stream).keep_alive(axum::response::sse::KeepAlive::default())
}

/// HTTP Endpoint: Returns active or preview synchronization plans across backends.
pub async fn api_sync_plan(State(client): State<Arc<dyn DaemonClientPort>>) -> impl IntoResponse {
    match client.send_command("get_plan").await {
        Ok(raw) => {
            let json_val: serde_json::Value =
                serde_json::from_str(&raw).unwrap_or_else(|_| json!([]));
            Json(json_val).into_response()
        }
        Err(_) => Json(json!([])).into_response(),
    }
}

/// HTTP Endpoint: Runs integrity verification across active backends.
pub async fn api_verify(State(client): State<Arc<dyn DaemonClientPort>>) -> impl IntoResponse {
    match client.send_command("verify").await {
        Ok(raw) => {
            let json_val: serde_json::Value =
                serde_json::from_str(&raw).unwrap_or_else(|_| json!([]));
            Json(json_val).into_response()
        }
        Err(_) => Json(json!([])).into_response(),
    }
}

/// HTTP Endpoint: Scans active backends for duplicate files.
pub async fn api_dedupe(State(client): State<Arc<dyn DaemonClientPort>>) -> impl IntoResponse {
    match client.send_command("dedupe").await {
        Ok(raw) => {
            let json_val: serde_json::Value =
                serde_json::from_str(&raw).unwrap_or_else(|_| json!([]));
            Json(json_val).into_response()
        }
        Err(_) => Json(json!([])).into_response(),
    }
}

/// HTTP Endpoint: Computes storage analytics across active backends.
pub async fn api_analytics(State(client): State<Arc<dyn DaemonClientPort>>) -> impl IntoResponse {
    match client.send_command("stats").await {
        Ok(raw) => {
            let json_val: serde_json::Value =
                serde_json::from_str(&raw).unwrap_or_else(|_| json!([]));
            Json(json_val).into_response()
        }
        Err(_) => Json(json!([])).into_response(),
    }
}

/// HTTP Endpoint: Builds remote directory trees across active backends.
pub async fn api_tree(State(client): State<Arc<dyn DaemonClientPort>>) -> impl IntoResponse {
    match client.send_command("tree").await {
        Ok(raw) => {
            let json_val: serde_json::Value =
                serde_json::from_str(&raw).unwrap_or_else(|_| json!([]));
            Json(json_val).into_response()
        }
        Err(_) => Json(json!([])).into_response(),
    }
}

/// HTTP Endpoint: Lists archived file versions in the versioning trash directory.
pub async fn api_trash_list(State(client): State<Arc<dyn DaemonClientPort>>) -> impl IntoResponse {
    match client.send_command("trash_list").await {
        Ok(raw) => {
            let json_val: serde_json::Value =
                serde_json::from_str(&raw).unwrap_or_else(|_| json!([]));
            Json(json_val).into_response()
        }
        Err(_) => Json(json!([])).into_response(),
    }
}

#[derive(serde::Deserialize)]
pub struct RestoreTrashRequest {
    pub archive_id: String,
}

/// HTTP Endpoint: Restores an archived file version from the trash directory.
pub async fn api_trash_restore(
    State(client): State<Arc<dyn DaemonClientPort>>,
    Json(payload): axum::Json<RestoreTrashRequest>,
) -> impl IntoResponse {
    let cmd = format!("trash_restore {}", payload.archive_id);
    match client.send_command(&cmd).await {
        Ok(raw) => {
            let trimmed = raw.trim();
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
                Json(val).into_response()
            } else {
                Json(json!({ "error": trimmed })).into_response()
            }
        }
        Err(e) => (
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Could not connect to daemon socket: {}", e) })),
        )
            .into_response(),
    }
}

/// HTTP Endpoint: Lists all content-addressable cloud snapshots across active backends.
pub async fn api_snapshots_list(
    State(client): State<Arc<dyn DaemonClientPort>>,
) -> impl IntoResponse {
    match client.send_command("snapshot_list").await {
        Ok(raw) => {
            let json_val: serde_json::Value =
                serde_json::from_str(&raw).unwrap_or_else(|_| json!([]));
            Json(json_val).into_response()
        }
        Err(_) => Json(json!([])).into_response(),
    }
}

#[derive(serde::Deserialize)]
pub struct CreateSnapshotRequest {
    pub label: Option<String>,
}

/// HTTP Endpoint: Creates a content-addressable deduplicated snapshot across active backends.
pub async fn api_snapshots_create(
    State(client): State<Arc<dyn DaemonClientPort>>,
    Json(payload): axum::Json<CreateSnapshotRequest>,
) -> impl IntoResponse {
    let label = payload.label.unwrap_or_else(|| "manual".to_string());
    let cmd = format!("snapshot_create {}", label);
    match client.send_command(&cmd).await {
        Ok(raw) => {
            let json_val: serde_json::Value =
                serde_json::from_str(&raw).unwrap_or_else(|_| json!([]));
            Json(json_val).into_response()
        }
        Err(e) => (
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Could not connect to daemon socket: {}", e) })),
        )
            .into_response(),
    }
}

/// HTTP Endpoint: Returns active configuration parsed as JSON.
pub async fn api_get_config() -> impl IntoResponse {
    let config_file = if std::path::Path::new(PRIVATE_CONFIG_FILE).exists() {
        PRIVATE_CONFIG_FILE
    } else {
        DEFAULT_CONFIG_FILE
    };

    match std::fs::read_to_string(config_file) {
        Ok(content) => match toml::from_str::<serde_json::Value>(&content) {
            Ok(val) => Json(val).into_response(),
            Err(e) => (
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": format!("Failed to parse config TOML: {}", e) })),
            )
                .into_response(),
        },
        Err(e) => (
            axum::http::StatusCode::NOT_FOUND,
            Json(json!({ "error": format!("Config file not found: {}", e) })),
        )
            .into_response(),
    }
}

/// HTTP Endpoint: Saves configuration and notifies daemon.
pub async fn api_save_config(
    State(client): State<Arc<dyn DaemonClientPort>>,
    Json(payload): axum::Json<serde_json::Value>,
) -> impl IntoResponse {
    let config_file = if std::path::Path::new(PRIVATE_CONFIG_FILE).exists() {
        PRIVATE_CONFIG_FILE
    } else {
        DEFAULT_CONFIG_FILE
    };

    match toml::to_string_pretty(&payload) {
        Ok(toml_str) => match tokio::fs::write(config_file, toml_str).await {
            Ok(_) => {
                let _ = client.send_command("reload").await;
                Json(json!({ "status": "saved", "config_file": config_file })).into_response()
            }
            Err(e) => (
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": format!("Failed to write config file: {}", e) })),
            )
                .into_response(),
        },
        Err(e) => (
            axum::http::StatusCode::BAD_REQUEST,
            Json(json!({ "error": format!("Failed to serialize TOML: {}", e) })),
        )
            .into_response(),
    }
}

#[derive(serde::Deserialize)]
pub struct BrowseQuery {
    pub path: Option<String>,
}

#[derive(serde::Serialize)]
pub struct DirectoryEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
}

#[derive(serde::Serialize)]
pub struct DirectoryListing {
    pub current_path: String,
    pub parent_path: Option<String>,
    pub entries: Vec<DirectoryEntry>,
}

/// HTTP Endpoint: Lists directory entries for file/folder browsing.
pub async fn api_browse(
    axum::extract::Query(query): axum::extract::Query<BrowseQuery>,
) -> impl IntoResponse {
    let home = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_else(|_| ".".to_string());

    let target_path = match query.path {
        Some(ref p) if !p.trim().is_empty() => p.clone(),
        _ => home.clone(),
    };

    let p = std::path::Path::new(&target_path);
    if !p.exists() {
        return (
            axum::http::StatusCode::NOT_FOUND,
            Json(json!({ "error": format!("Path does not exist: {}", target_path) })),
        )
            .into_response();
    }

    let parent_path = p.parent().map(|parent| parent.to_string_lossy().to_string());
    let mut entries = Vec::new();

    #[cfg(windows)]
    if query.path.is_none() || query.path.as_deref() == Some("") {
        for drive in b'A'..=b'Z' {
            let drive_str = format!("{}:\\", drive as char);
            if std::path::Path::new(&drive_str).exists() {
                entries.push(DirectoryEntry {
                    name: drive_str.clone(),
                    path: drive_str,
                    is_dir: true,
                });
            }
        }
    }

    if let Ok(mut dir) = tokio::fs::read_dir(p).await {
        while let Ok(Some(entry)) = dir.next_entry().await {
            let file_name = entry.file_name().to_string_lossy().to_string();
            if file_name.starts_with('.') {
                continue;
            }
            if let Ok(ft) = entry.file_type().await {
                if ft.is_dir() {
                    entries.push(DirectoryEntry {
                        name: file_name,
                        path: entry.path().to_string_lossy().to_string(),
                        is_dir: true,
                    });
                }
            }
        }
    }

    entries.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));

    Json(DirectoryListing {
        current_path: target_path,
        parent_path,
        entries,
    })
    .into_response()
}

#[derive(serde::Deserialize)]
pub struct MkdirRequest {
    pub path: String,
}

/// HTTP Endpoint: Creates a directory.
pub async fn api_mkdir(Json(payload): axum::Json<MkdirRequest>) -> impl IntoResponse {
    match tokio::fs::create_dir_all(&payload.path).await {
        Ok(_) => Json(json!({ "status": "created", "path": payload.path })).into_response(),
        Err(e) => (
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Failed to create directory: {}", e) })),
        )
            .into_response(),
    }
}

#[derive(serde::Deserialize)]
pub struct TransferRequest {
    pub source: String,
    pub destination: String,
    pub remote_path: Option<String>,
}

/// HTTP Endpoint: Executes cloud-to-cloud transfer between providers.
pub async fn api_transfer(
    State(client): State<Arc<dyn DaemonClientPort>>,
    Json(payload): axum::Json<TransferRequest>,
) -> impl IntoResponse {
    let sub = payload.remote_path.as_deref().unwrap_or("");
    let cmd = format!("transfer {} {} {}", payload.source, payload.destination, sub);
    match client.send_command(&cmd).await {
        Ok(raw) => {
            let trimmed = raw.trim();
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(trimmed) {
                Json(v).into_response()
            } else {
                Json(json!({ "status": trimmed })).into_response()
            }
        }
        Err(e) => (
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": format!("Could not connect to daemon: {}", e) })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::MockDaemonClient;

    #[tokio::test]
    async fn test_api_conflicts_with_mock() {
        let client: Arc<dyn DaemonClientPort> = Arc::new(MockDaemonClient::new(|cmd| {
            if cmd == "conflicts" {
                Ok(r#"[{"path":"file.txt","reason":"ModifiedBoth"}]"#.to_string())
            } else {
                Err(crate::client::DaemonClientError::CommandFailed(
                    "unknown".into(),
                ))
            }
        }));

        let resp = api_conflicts(State(client)).await.into_response();
        assert_eq!(resp.status(), axum::http::StatusCode::OK);
    }

    #[tokio::test]
    async fn test_api_status_with_mock() {
        let client: Arc<dyn DaemonClientPort> = Arc::new(MockDaemonClient::new(|cmd| {
            if cmd == "status" {
                Ok(
                    "Watch Dir: /sync\nBackends: [local (ok)]\nSyncing: false\nPaused: false"
                        .to_string(),
                )
            } else {
                Err(crate::client::DaemonClientError::CommandFailed(
                    "unknown".into(),
                ))
            }
        }));

        let resp = api_status(State(client)).await.into_response();
        assert_eq!(resp.status(), axum::http::StatusCode::OK);
    }

    #[tokio::test]
    async fn test_api_pause_resume_sync_with_mock() {
        let client: Arc<dyn DaemonClientPort> = Arc::new(MockDaemonClient::new(|cmd| match cmd {
            "pause" => Ok("Paused".to_string()),
            "resume" => Ok("Resumed".to_string()),
            "sync" => Ok("Sync initiated".to_string()),
            _ => Err(crate::client::DaemonClientError::CommandFailed(
                "unknown".into(),
            )),
        }));

        let pause_resp = api_pause(State(client.clone())).await.into_response();
        assert_eq!(pause_resp.status(), axum::http::StatusCode::OK);

        let resume_resp = api_resume(State(client.clone())).await.into_response();
        assert_eq!(resume_resp.status(), axum::http::StatusCode::OK);

        let sync_resp = api_sync(State(client)).await.into_response();
        assert_eq!(sync_resp.status(), axum::http::StatusCode::OK);
    }

    #[tokio::test]
    async fn test_api_disconnected_graceful_fallback() {
        let client: Arc<dyn DaemonClientPort> = Arc::new(MockDaemonClient::new(|_| {
            Err(crate::client::DaemonClientError::ConnectionFailed(
                "Connection refused".into(),
            ))
        }));

        let status_resp = api_status(State(client.clone())).await.into_response();
        assert_eq!(status_resp.status(), axum::http::StatusCode::OK);

        let conflicts_resp = api_conflicts(State(client)).await.into_response();
        assert_eq!(conflicts_resp.status(), axum::http::StatusCode::OK);
    }

    #[tokio::test]
    async fn test_api_reload_and_stop() {
        let client: Arc<dyn DaemonClientPort> = Arc::new(MockDaemonClient::new(|cmd| match cmd {
            "reload" => Ok("Configuration reloaded".to_string()),
            "stop" => Ok("Daemon stopping".to_string()),
            _ => Err(crate::client::DaemonClientError::CommandFailed(
                "fail".into(),
            )),
        }));

        let reload_resp = api_reload(State(client.clone())).await.into_response();
        assert_eq!(reload_resp.status(), axum::http::StatusCode::OK);

        let stop_resp = api_stop(State(client)).await.into_response();
        assert_eq!(stop_resp.status(), axum::http::StatusCode::OK);
    }

    #[tokio::test]
    async fn test_api_clear_and_resolve_conflict() {
        let client: Arc<dyn DaemonClientPort> = Arc::new(MockDaemonClient::new(|cmd| {
            if cmd.starts_with("clear ") {
                Ok("Cleared provider".to_string())
            } else if cmd.starts_with("resolve_conflict ") {
                Ok("Resolved successfully".to_string())
            } else {
                Err(crate::client::DaemonClientError::CommandFailed(
                    "fail".into(),
                ))
            }
        }));

        let clear_payload = axum::Json(ClearRequest {
            provider: "dropbox".into(),
        });
        let clear_resp = api_clear(State(client.clone()), clear_payload)
            .await
            .into_response();
        assert_eq!(clear_resp.status(), axum::http::StatusCode::OK);

        let resolve_payload = axum::Json(ResolveConflictRequest {
            rel_path: "conflict.txt".into(),
            resolution: "use_local".into(),
        });
        let resolve_resp = api_resolve_conflict(State(client), resolve_payload)
            .await
            .into_response();
        assert_eq!(resolve_resp.status(), axum::http::StatusCode::OK);
    }

    #[tokio::test]
    async fn test_api_sync_plan_and_logs() {
        let client: Arc<dyn DaemonClientPort> = Arc::new(MockDaemonClient::new(|cmd| {
            if cmd == "get_plan" {
                Ok(r#"[{"action":"upload","path":"test.txt"}]"#.to_string())
            } else if cmd == "get_log" {
                Ok("Status: OK\n\nLog line 1\nLog line 2".to_string())
            } else {
                Err(crate::client::DaemonClientError::CommandFailed(
                    "fail".into(),
                ))
            }
        }));

        let plan_resp = api_sync_plan(State(client.clone())).await.into_response();
        assert_eq!(plan_resp.status(), axum::http::StatusCode::OK);

        let logs_resp = api_logs(State(client)).await.into_response();
        assert_eq!(logs_resp.status(), axum::http::StatusCode::OK);
    }

    #[tokio::test]
    async fn test_serve_index() {
        let html = serve_index().await;
        assert!(html.0.contains("CloudSync Control Center"));
    }

    #[test]
    fn test_daemon_client_error_display() {
        let conn_err = crate::client::DaemonClientError::ConnectionFailed("refused".into());
        assert!(format!("{}", conn_err).contains("refused"));

        let io_err: crate::client::DaemonClientError = std::io::Error::other("disk fault").into();
        assert!(format!("{}", io_err).contains("disk fault"));

        let ser_err = crate::client::DaemonClientError::Serialization("bad json".into());
        assert!(format!("{}", ser_err).contains("bad json"));

        let cmd_err = crate::client::DaemonClientError::CommandFailed("bad command".into());
        assert!(format!("{}", cmd_err).contains("bad command"));
    }

    #[tokio::test]
    async fn test_api_extended_endpoints() {
        let client: Arc<dyn DaemonClientPort> = Arc::new(MockDaemonClient::new(|cmd| match cmd {
            "verify" => Ok(r#"[{"status":"ok"}]"#.to_string()),
            "dedupe" => Ok(r#"[{"group":"1"}]"#.to_string()),
            "stats" => Ok(r#"{"total_files":42}"#.to_string()),
            "tree" => Ok(r#"[{"name":"root"}]"#.to_string()),
            "trash_list" => Ok(r#"[{"id":"trash_1"}]"#.to_string()),
            c if c.starts_with("trash_restore ") => Ok(r#"{"restored":true}"#.to_string()),
            "snapshot_list" => Ok(r#"[{"id":"snap_1"}]"#.to_string()),
            c if c.starts_with("snapshot_create ") => Ok(r#"{"id":"snap_2"}]"#.to_string()),
            _ => Err(crate::client::DaemonClientError::CommandFailed(
                "unknown".into(),
            )),
        }));

        assert_eq!(
            api_verify(State(client.clone()))
                .await
                .into_response()
                .status(),
            axum::http::StatusCode::OK
        );
        assert_eq!(
            api_dedupe(State(client.clone()))
                .await
                .into_response()
                .status(),
            axum::http::StatusCode::OK
        );
        assert_eq!(
            api_analytics(State(client.clone()))
                .await
                .into_response()
                .status(),
            axum::http::StatusCode::OK
        );
        assert_eq!(
            api_tree(State(client.clone()))
                .await
                .into_response()
                .status(),
            axum::http::StatusCode::OK
        );
        assert_eq!(
            api_trash_list(State(client.clone()))
                .await
                .into_response()
                .status(),
            axum::http::StatusCode::OK
        );

        let restore_resp = api_trash_restore(
            State(client.clone()),
            axum::Json(RestoreTrashRequest {
                archive_id: "arch_1".into(),
            }),
        )
        .await
        .into_response();
        assert_eq!(restore_resp.status(), axum::http::StatusCode::OK);

        assert_eq!(
            api_snapshots_list(State(client.clone()))
                .await
                .into_response()
                .status(),
            axum::http::StatusCode::OK
        );

        let snap_resp = api_snapshots_create(
            State(client),
            axum::Json(CreateSnapshotRequest {
                label: Some("test_snap".into()),
            }),
        )
        .await
        .into_response();
        assert_eq!(snap_resp.status(), axum::http::StatusCode::OK);
    }
}
