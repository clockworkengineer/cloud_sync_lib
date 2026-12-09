//! # Cloud Sync Daemon
//!
//! A background daemon that monitors a local watched directory for file modifications,
//! creations, and deletions using the `notify` crate, and synchronizes those changes
//! to all configured and enabled cloud storage providers.

use cloud_sync_daemon::{
    build_backends, config, control, engine, watcher, BackendManager, DaemonState,
    ProcessLifecycle, WorkspaceContext, DAEMON_BIND_ADDR,
};
use notify::{Config, Event, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::fs;
use tokio::sync::{mpsc, Mutex};
use tracing::{error, info};
use tracing_subscriber::{fmt, prelude::*, EnvFilter};

#[allow(unused_imports)]
use config::{is_provider_enabled, load_or_create_config, DEFAULT_CONFIG_FILE};
use control::handle_control_command;
use watcher::handle_event;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let raw_args: Vec<String> = std::env::args().collect();
    run_daemon_with_args(raw_args).await
}

pub async fn run_daemon_with_args(raw_args: Vec<String>) -> Result<(), Box<dyn std::error::Error>> {
    let mut cli_log_file = None;
    let mut cli_state_dir: Option<PathBuf> = None;
    let mut config_file = if std::path::Path::new("private_config.toml").exists() {
        "private_config.toml".to_string()
    } else if std::path::Path::new("config.toml").exists() {
        "config.toml".to_string()
    } else {
        config::get_default_config_path()
            .to_string_lossy()
            .to_string()
    };
    let mut ui_addr = None;
    let mut control_addr = DAEMON_BIND_ADDR.to_string();
    let mut clear_remote = None;
    let mut single_shot = false;
    let mut pmu_hook = None;
    let mut cli_dry_run = false;
    let mut cli_conflict_policy = None;
    let mut cli_excludes = Vec::new();

    let mut i = 1;
    while i < raw_args.len() {
        if (raw_args[i] == "--log-file" || raw_args[i] == "--log") && i + 1 < raw_args.len() {
            cli_log_file = Some(raw_args[i + 1].clone());
            i += 2;
        } else if raw_args[i] == "--ui-addr" && i + 1 < raw_args.len() {
            ui_addr = Some(raw_args[i + 1].clone());
            i += 2;
        } else if raw_args[i] == "--control-addr" && i + 1 < raw_args.len() {
            control_addr = raw_args[i + 1].clone();
            i += 2;
        } else if raw_args[i] == "--clear-remote" && i + 1 < raw_args.len() {
            clear_remote = Some(raw_args[i + 1].clone());
            i += 2;
        } else if raw_args[i] == "--single-shot" || raw_args[i] == "-s" {
            single_shot = true;
            i += 1;
        } else if raw_args[i] == "--pmu-hook" && i + 1 < raw_args.len() {
            pmu_hook = Some(raw_args[i + 1].clone());
            i += 2;
        } else if raw_args[i] == "--dry-run" {
            cli_dry_run = true;
            i += 1;
        } else if raw_args[i] == "--conflict-policy" && i + 1 < raw_args.len() {
            let policy_str = raw_args[i + 1].clone();
            let policy = match policy_str.as_str() {
                "rename-local" => cloud_sync_lib::ConflictPolicy::RenameLocal,
                "rename-remote" => cloud_sync_lib::ConflictPolicy::RenameRemote,
                "keep-newer" => cloud_sync_lib::ConflictPolicy::KeepNewer,
                "keep-local" => cloud_sync_lib::ConflictPolicy::KeepLocal,
                "keep-remote" => cloud_sync_lib::ConflictPolicy::KeepRemote,
                "manual" => cloud_sync_lib::ConflictPolicy::Manual,
                _ => {
                    eprintln!(
                        "Unknown conflict policy: '{}'. Using RenameLocal.",
                        policy_str
                    );
                    cloud_sync_lib::ConflictPolicy::RenameLocal
                }
            };
            cli_conflict_policy = Some(policy);
            i += 2;
        } else if raw_args[i] == "--exclude" && i + 1 < raw_args.len() {
            cli_excludes.push(raw_args[i + 1].clone());
            i += 2;
        } else if (raw_args[i] == "--state-dir" || raw_args[i] == "--state-directory")
            && i + 1 < raw_args.len()
        {
            cli_state_dir = Some(PathBuf::from(&raw_args[i + 1]));
            i += 2;
        } else if raw_args[i].ends_with(".log") {
            cli_log_file = Some(raw_args[i].clone());
            i += 1;
        } else {
            config_file = raw_args[i].clone();
            i += 1;
        }
    }

    // Load configuration to obtain configured log_file and settings
    std::env::set_var("CLOUDSYNC_CONFIG_PATH", &config_file);
    let config = load_or_create_config(&config_file).await?;

    // Determine target log file: CLI flag > config file > default "daemon.log"
    let resolved_log_file = cli_log_file
        .or_else(|| config.log_file.clone())
        .unwrap_or_else(|| "daemon.log".to_string());

    let mut log_path = std::path::PathBuf::from(&resolved_log_file);
    if log_path.is_relative() {
        if let Some(cfg_parent) = std::path::Path::new(&config_file).parent() {
            if !cfg_parent.as_os_str().is_empty() {
                log_path = cfg_parent.join(log_path);
            }
        }
    }

    let raw_directory = log_path
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."));
    let mut directory = if raw_directory.as_os_str().is_empty() {
        std::path::Path::new(".")
    } else {
        raw_directory
    }
    .to_path_buf();
    let _ = std::fs::create_dir_all(&directory);

    // Verify directory is writable; if not (e.g. Program Files / read-only directory), fall back to AppData or Temp
    let test_probe = directory.join(".log_probe");
    let is_dir_writable = match std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&test_probe)
    {
        Ok(_) => {
            let _ = std::fs::remove_file(&test_probe);
            true
        }
        Err(_) => false,
    };

    if !is_dir_writable {
        let fallback_dir = std::env::var("APPDATA")
            .map(|a| PathBuf::from(a).join("com.cloudsync.app"))
            .unwrap_or_else(|_| {
                std::env::var("TEMP")
                    .map(PathBuf::from)
                    .unwrap_or_else(|_| PathBuf::from("."))
            });
        let _ = std::fs::create_dir_all(&fallback_dir);
        directory = fallback_dir;
    }

    let file_name = log_path
        .file_name()
        .unwrap_or_else(|| std::ffi::OsStr::new("daemon.log"))
        .to_string_lossy()
        .to_string();

    let final_log_path = directory.join(&file_name);

    let (non_blocking, _log_guard) = match std::panic::catch_unwind(|| {
        let appender = tracing_appender::rolling::never(&directory, &file_name);
        tracing_appender::non_blocking(appender)
    }) {
        Ok((nb, guard)) => (Some(nb), Some(guard)),
        Err(_) => (None, None),
    };

    let clean_log_path = if let Ok(canon) = std::fs::canonicalize(&final_log_path) {
        let s = canon.to_string_lossy().to_string();
        if let Some(stripped) = s.strip_prefix(r"\\?\") {
            stripped.to_string()
        } else {
            s
        }
    } else {
        final_log_path.to_string_lossy().to_string()
    };

    let subscriber = tracing_subscriber::registry()
        .with(fmt::layer())
        .with(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")));

    if let Some(nb) = non_blocking {
        subscriber.with(fmt::layer().with_writer(nb)).init();
    } else {
        subscriber.init();
    }

    info!(
        "Starting Cloud Sync Daemon using config: {}...",
        config_file
    );
    info!("Active log file: {}", clean_log_path);
    if let Some(ref addr) = ui_addr {
        info!("Web UI server address: {}", addr);
    }

    // Apply error recovery configuration globally
    if let Some(ref recovery) = config.error_recovery {
        let mut retry_config = cloud_sync_lib::get_global_retry_config();
        if let Some(max_retries) = recovery.max_retries {
            retry_config.max_attempts = max_retries + 1;
        }
        if let Some(delay_ms) = recovery.initial_delay_ms {
            retry_config.initial_delay = std::time::Duration::from_millis(delay_ms);
        }
        if let Some(mult) = recovery.multiplier {
            retry_config.multiplier = mult;
        }
        cloud_sync_lib::set_global_retry_config(retry_config);
        info!(
            "Applied global error recovery configuration: {:?}",
            retry_config
        );
    }

    // Ensure the directories exist
    let mut watch_dir_path = std::path::PathBuf::from(&config.watch_directory);
    if watch_dir_path.is_relative() {
        if let Some(cfg_parent) = std::path::Path::new(&config_file).parent() {
            if !cfg_parent.as_os_str().is_empty() {
                watch_dir_path = cfg_parent.join(watch_dir_path);
            }
        }
    }
    fs::create_dir_all(&watch_dir_path).await?;
    let watch_dir = fs::canonicalize(&watch_dir_path).await?;
    info!("Watching directory: {:?}", watch_dir);

    // Resolve sync state directory (CLI arg > config file > default "sync_state")
    let mut state_dir = cli_state_dir
        .or_else(|| config.state_directory.clone())
        .unwrap_or_else(|| PathBuf::from("sync_state"));
    if state_dir.is_relative() {
        if let Some(cfg_parent) = std::path::Path::new(&config_file).parent() {
            if !cfg_parent.as_os_str().is_empty() {
                state_dir = cfg_parent.join(state_dir);
            }
        }
    }
    let _ = fs::create_dir_all(&state_dir).await;
    info!("Sync state directory: {:?}", state_dir);
    engine::migrate_legacy_state_files(&watch_dir, &state_dir).await;

    // Initialize gitignore matcher
    let mut final_excludes = config.exclude.clone().unwrap_or_default();
    final_excludes.extend(cli_excludes);
    let gitignore = watcher::build_gitignore(&watch_dir, &Some(final_excludes.clone()));
    let exclude = Some(final_excludes);

    let conflict_policy = cli_conflict_policy
        .or(config.conflict_policy)
        .unwrap_or(cloud_sync_lib::ConflictPolicy::RenameLocal);

    let dry_run = if cli_dry_run {
        true
    } else {
        config.dry_run.unwrap_or(false)
    };

    // Initialize rate limiters
    let upload_limiter = if config.max_upload_rate.is_some() || config.bandwidth_schedule.is_some()
    {
        let initial_rate = config.max_upload_rate.unwrap_or(0);
        Some(cloud_sync_lib::rate_limit::TokenBucket::new(
            initial_rate * 1024,
        ))
    } else {
        None
    };
    let download_limiter =
        if config.max_download_rate.is_some() || config.bandwidth_schedule.is_some() {
            let initial_rate = config.max_download_rate.unwrap_or(0);
            Some(cloud_sync_lib::rate_limit::TokenBucket::new(
                initial_rate * 1024,
            ))
        } else {
            None
        };

    // Initialize Providers
    let backends = build_backends(&config, upload_limiter.clone(), download_limiter.clone());

    let (event_tx, _) = tokio::sync::broadcast::channel::<String>(100);

    if single_shot {
        info!("Running single-shot bidirectional synchronization...");
        for active_backend in &backends {
            let safe_name = active_backend
                .backend
                .name()
                .to_lowercase()
                .replace(" ", "_");
            let state_file_path =
                engine::resolve_state_file_path(&state_dir, &watch_dir, &safe_name).await;
            info!("Syncing backend: {}", active_backend.backend.name());
            if let Err(e) = engine::sync_bidirectional(
                &watch_dir,
                active_backend.backend.clone(),
                active_backend.policy,
                &state_file_path,
                &gitignore,
                config.max_concurrency.unwrap_or(4),
                conflict_policy,
                dry_run,
                active_backend.selective_sync.clone(),
                Some(event_tx.clone()),
            )
            .await
            {
                error!(
                    "Bidirectional sync failed for backend '{}': {}",
                    active_backend.backend.name(),
                    e
                );
            }
        }
        info!("Single-shot synchronization completed.");

        let active_pmu_hook = pmu_hook.or(config.pmu_hook.clone());
        if let Some(hook) = active_pmu_hook {
            info!("Executing PMU completion hook: {}", hook);
            #[cfg(target_os = "windows")]
            let mut cmd = std::process::Command::new("cmd");
            #[cfg(target_os = "windows")]
            cmd.args(["/C", &hook]);

            #[cfg(not(target_os = "windows"))]
            let mut cmd = std::process::Command::new("sh");
            #[cfg(not(target_os = "windows"))]
            cmd.args(["-c", &hook]);

            match cmd.status() {
                Ok(status) => info!("PMU hook exited with status: {}", status),
                Err(e) => error!("Failed to execute PMU hook: {}", e),
            }
        }
        return Ok(());
    }

    if let Some(target_provider) = clear_remote {
        let matching_backend = backends
            .iter()
            .find(|ab| ab.backend.name().eq_ignore_ascii_case(&target_provider));
        match matching_backend {
            Some(active_backend) => {
                let backend = active_backend.backend.clone();
                info!("Clearing all files on remote provider: {}", backend.name());
                let items = backend.list("").await?;
                for item in items {
                    let path_str = item.path.to_string_lossy();
                    info!("Deleting remote item: {}", path_str);
                    if let Err(e) = backend.delete(&path_str).await {
                        error!("Failed to delete remote item '{}': {}", path_str, e);
                    }
                }
                info!("Successfully cleared remote provider: {}", backend.name());
                return Ok(());
            }
            None => {
                error!(
                    "No enabled provider found matching name: '{}'",
                    target_provider
                );
                return Err("Provider not found or disabled".into());
            }
        }
    }

    info!("Active cloud storage backends:");
    for active_backend in &backends {
        info!(" - {}", active_backend.backend.name());
    }

    // Wrap decomposed state in Mutex/Arc (SRP)
    let lifecycle = ProcessLifecycle {
        paused: false,
        syncing: false,
        dry_run,
        event_tx,
    };
    let backend_manager = BackendManager::new(backends);
    let workspace = WorkspaceContext::new(
        watch_dir.clone(),
        state_dir.clone(),
        config_file.clone(),
        clean_log_path,
        gitignore,
        exclude,
    );
    let state = Arc::new(Mutex::new(DaemonState::new(
        lifecycle,
        backend_manager,
        workspace,
        cloud_sync_daemon::engine::conflict::ConflictManager::new(),
        conflict_policy,
        upload_limiter,
        download_limiter,
        config.max_concurrency.unwrap_or(4),
        ui_addr,
    )));

    // Spawn background dynamic rate limiter task if a schedule is defined
    if let Some(ref schedule) = config.bandwidth_schedule {
        let schedule_clone = schedule.clone();
        let state_limit = state.clone();
        let default_upload = config.max_upload_rate.unwrap_or(0);
        let default_download = config.max_download_rate.unwrap_or(0);

        tokio::spawn(async move {
            loop {
                tokio::time::sleep(tokio::time::Duration::from_secs(5)).await;
                let now = chrono::Local::now().time();

                // Find matching schedule
                let mut active_upload = None;
                let mut active_download = None;

                for window in &schedule_clone {
                    let start_parts: Vec<&str> = window.start_time.split(':').collect();
                    let end_parts: Vec<&str> = window.end_time.split(':').collect();

                    if start_parts.len() == 2 && end_parts.len() == 2 {
                        if let (Ok(sh), Ok(sm), Ok(eh), Ok(em)) = (
                            start_parts[0].parse::<u32>(),
                            start_parts[1].parse::<u32>(),
                            end_parts[0].parse::<u32>(),
                            end_parts[1].parse::<u32>(),
                        ) {
                            if let (Some(start_time), Some(end_time)) = (
                                chrono::NaiveTime::from_hms_opt(sh, sm, 0),
                                chrono::NaiveTime::from_hms_opt(eh, em, 0),
                            ) {
                                let in_window = if start_time <= end_time {
                                    now >= start_time && now <= end_time
                                } else {
                                    now >= start_time || now <= end_time
                                };

                                if in_window {
                                    active_upload = window.max_upload_rate;
                                    active_download = window.max_download_rate;
                                    break;
                                }
                            }
                        }
                    }
                }

                let target_upload = active_upload.unwrap_or(default_upload);
                let target_download = active_download.unwrap_or(default_download);

                let s = state_limit.lock().await;
                if let Some(ref limiter) = s.upload_limiter {
                    let cur_rate = limiter.rate() / 1024;
                    if cur_rate != target_upload {
                        info!(
                            "Dynamic Scheduler: Adjusting upload limit to {} KB/s",
                            target_upload
                        );
                        limiter.set_rate(target_upload * 1024);
                    }
                }
                if let Some(ref limiter) = s.download_limiter {
                    let cur_rate = limiter.rate() / 1024;
                    if cur_rate != target_download {
                        info!(
                            "Dynamic Scheduler: Adjusting download limit to {} KB/s",
                            target_download
                        );
                        limiter.set_rate(target_download * 1024);
                    }
                }
            }
        });
    }

    // Spawn periodic backend health check task
    let state_health = state.clone();
    tokio::spawn(async move {
        loop {
            info!("Backend health check started.");
            let backends = {
                let s = state_health.lock().await;
                s.backends.active().to_vec()
            };

            for active_backend in backends {
                let name = active_backend.backend.name().to_string();
                info!("Checking health of provider: {}", name);
                match active_backend.backend.list("").await {
                    Ok(_) => {
                        let mut s = state_health.lock().await;
                        s.backends.clear_error(&name);
                    }
                    Err(e) => {
                        let err_str = e.to_string();
                        error!("Health check failed for provider '{}': {}", name, err_str);
                        let mut s = state_health.lock().await;
                        s.backends.record_error(&name, err_str);
                    }
                }
            }
            info!("Backend health check finished.");

            tokio::time::sleep(tokio::time::Duration::from_secs(30)).await;
        }
    });

    // Set up mpsc channel for events
    let (tx, mut rx) = mpsc::channel::<notify::Result<Event>>(100);

    // Set up file watcher
    let rt = tokio::runtime::Handle::current();
    let mut watcher = RecommendedWatcher::new(
        move |res| {
            rt.block_on(async {
                tx.send(res).await.ok();
            });
        },
        Config::default().with_compare_contents(true),
    )?;

    watcher.watch(&watch_dir, RecursiveMode::Recursive)?;

    // Spawn periodic remote pull synchronization loop
    let pull_interval = config.pull_interval_secs.unwrap_or(30);
    let state_pull = state.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(tokio::time::Duration::from_secs(pull_interval)).await;

            let (
                paused,
                backends,
                watch_dir,
                gitignore,
                max_concurrency,
                conflict_policy,
                dry_run,
                event_tx_pull,
            ) = {
                let s = state_pull.lock().await;
                (
                    s.lifecycle.paused,
                    s.backends.active().to_vec(),
                    s.workspace.watch_dir.clone(),
                    s.workspace.gitignore.clone(),
                    s.max_concurrency,
                    s.conflict_policy,
                    s.lifecycle.dry_run,
                    s.lifecycle.event_tx.clone(),
                )
            };

            if paused {
                continue;
            }

            info!("Periodic bidirectional sync started...");
            for active_backend in &backends {
                let safe_name = active_backend
                    .backend
                    .name()
                    .to_lowercase()
                    .replace(" ", "_");
                let state_file_path =
                    engine::resolve_state_file_path(&state_dir, &watch_dir, &safe_name).await;
                if let Err(e) = engine::sync_bidirectional(
                    &watch_dir,
                    active_backend.backend.clone(),
                    active_backend.policy,
                    &state_file_path,
                    &gitignore,
                    max_concurrency,
                    conflict_policy,
                    dry_run,
                    active_backend.selective_sync.clone(),
                    Some(event_tx_pull.clone()),
                )
                .await
                {
                    error!(
                        "Bidirectional sync failed for backend '{}': {}",
                        active_backend.backend.name(),
                        e
                    );
                }
            }
            info!("Periodic bidirectional sync completed.");
        }
    });

    info!("Daemon is listening for changes... Press Ctrl+C to exit.");

    // Setup channel for shutdown command control
    let (shutdown_tx, mut shutdown_rx) = mpsc::channel::<()>(1);

    // Spawn TCP control command listener
    let state_clone = state.clone();
    let shutdown_tx_clone = shutdown_tx.clone();
    let control_addr_clone = control_addr.clone();
    tokio::spawn(async move {
        let listener = match tokio::net::TcpListener::bind(&control_addr_clone).await {
            Ok(l) => l,
            Err(e) => {
                error!(
                    "Failed to bind TCP control socket on {}: {}",
                    control_addr_clone, e
                );
                return;
            }
        };
        info!(
            "Control command TCP socket listening on {}",
            control_addr_clone
        );

        loop {
            tokio::select! {
                conn = listener.accept() => {
                    if let Ok((mut socket, _)) = conn {
                        let state = state_clone.clone();
                        let shutdown_tx = shutdown_tx_clone.clone();
                        tokio::spawn(async move {
                            use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
                            let (reader, mut writer) = socket.split();
                            let mut reader = BufReader::new(reader);
                            let mut line = String::new();
                             if reader.read_line(&mut line).await.is_ok() {
                                 let cmd = line.trim();
                                 if cmd == "subscribe" {
                                     let mut rx = {
                                         let s = state.lock().await;
                                         s.lifecycle.event_tx.subscribe()
                                     };
                                     let _ = writer.write_all(b"Status: Subscribed\n").await;
                                     let _ = writer.flush().await;
                                     while let Ok(msg) = rx.recv().await {
                                         if writer.write_all(format!("{}\n", msg).as_bytes()).await.is_err() {
                                             break;
                                         }
                                         if writer.flush().await.is_err() {
                                             break;
                                         }
                                     }
                                 } else {
                                     let response = handle_control_command(cmd, &state, &shutdown_tx).await;
                                     let _ = writer.write_all(response.as_bytes()).await;
                                     let _ = writer.flush().await;
                                 }
                             }
                        });
                    }
                }
            }
        }
    });

    let active_locks = Arc::new(Mutex::new(HashMap::new()));

    // Process events or handle shutdown signal
    loop {
        tokio::select! {
            Some(res) = rx.recv() => {
                match res {
                    Ok(event) => {
                        handle_event(event, state.clone(), active_locks.clone()).await;
                    }
                    Err(e) => error!("Watcher error: {:?}", e),
                }
            }
            Some(_) = shutdown_rx.recv() => {
                info!("Shutdown command received. Stopping daemon gracefully...");
                break;
            }
            else => break,
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_run_daemon_single_shot_dry_run() {
        let temp = std::env::temp_dir().join(format!("test_daemon_run_{}", std::process::id()));
        let watch_dir = temp.join("watch");
        let state_dir = temp.join("state");
        std::fs::create_dir_all(&watch_dir).unwrap();
        std::fs::create_dir_all(&state_dir).unwrap();

        let cfg_file = temp.join("config.toml");
        let content = format!(
            r#"
watch_directory = "{}"
conflict_policy = "rename-local"
[providers.local_sim]
enabled = false
"#,
            watch_dir.to_string_lossy().replace('\\', "\\\\")
        );
        std::fs::write(&cfg_file, content).unwrap();

        let args = vec![
            "cloud_sync_daemon".to_string(),
            cfg_file.to_string_lossy().to_string(),
            "--state-dir".to_string(),
            state_dir.to_string_lossy().to_string(),
            "--control-addr".to_string(),
            "127.0.0.1:0".to_string(),
            "--dry-run".to_string(),
            "--single-shot".to_string(),
        ];

        let res = run_daemon_with_args(args).await;
        assert!(res.is_ok());

        let _ = std::fs::remove_dir_all(&temp);
    }
}
