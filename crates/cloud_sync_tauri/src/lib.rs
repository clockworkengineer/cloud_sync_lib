//! # Cloud Sync Tauri Mobile & Desktop Application
//!
//! Provides the cross-platform Tauri 2.0 shell, supporting both desktop execution
//! (sidecar process + Axum UI proxy) and native mobile execution on Android/iOS
//! (in-process `cloud_sync_daemon` synchronization engine with direct Tauri IPC).

pub mod client;
pub mod commands;
pub mod photos;

use cloud_sync_daemon::{
    build_backends, config, engine::conflict::ConflictManager, BackendManager, DaemonState,
    ProcessLifecycle, WorkspaceContext,
};
pub type SharedDaemonState = Arc<Mutex<cloud_sync_daemon::DaemonState>>;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::Manager;
use tokio::sync::Mutex;

/// Creates an in-process daemon state for mobile / standalone execution.
pub async fn create_in_process_state(
    watch_dir: PathBuf,
    state_dir: PathBuf,
    config_file: String,
) -> SharedDaemonState {
    let (event_tx, _) = tokio::sync::broadcast::channel::<String>(100);

    let app_config = config::load_or_create_config(&config_file)
        .await
        .unwrap_or_else(|_| config::AppConfig {
            watch_directory: watch_dir.clone(),
            ..Default::default()
        });

    let effective_watch_dir = if app_config.watch_directory.as_os_str().is_empty() {
        watch_dir
    } else {
        app_config.watch_directory.clone()
    };

    // Ensure effective watch_dir and state_dir exist
    let _ = tokio::fs::create_dir_all(&effective_watch_dir).await;
    let _ = tokio::fs::create_dir_all(&state_dir).await;

    let backends = build_backends(&app_config, None, None);

    let lifecycle = ProcessLifecycle::new(event_tx, false);
    let backend_manager = BackendManager::new(backends);
    let workspace = WorkspaceContext::new(
        effective_watch_dir,
        state_dir,
        config_file,
        "mobile_sync.log".to_string(),
        cloud_sync_lib::SyncIgnore::empty(),
        None,
    );

    Arc::new(Mutex::new(DaemonState::new(
        lifecycle,
        backend_manager,
        workspace,
        ConflictManager::new(),
        cloud_sync_lib::ConflictPolicy::RenameLocal,
        None,
        None,
        app_config.max_concurrency.unwrap_or(4),
        None,
    )))
}

/// Spawns a background task executing periodic synchronization passes at the specified interval.
pub fn spawn_periodic_sync_worker(state: SharedDaemonState, interval_secs: u64) {
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(tokio::time::Duration::from_secs(interval_secs)).await;

            let should_run = {
                let mut lock = state.lock().await;
                if lock.lifecycle.paused
                    || lock.lifecycle.syncing
                    || lock.backends.active().is_empty()
                {
                    false
                } else {
                    lock.lifecycle.syncing = true;
                    true
                }
            };

            if !should_run {
                continue;
            }

            let (
                watch_dir,
                state_dir,
                backends,
                gitignore,
                max_concurrency,
                conflict_policy,
                dry_run,
                event_tx,
            ) = {
                let lock = state.lock().await;
                (
                    lock.workspace.watch_dir.clone(),
                    lock.workspace.state_dir.clone(),
                    lock.backends.active().to_vec(),
                    lock.workspace.gitignore.clone(),
                    lock.max_concurrency,
                    lock.conflict_policy,
                    lock.lifecycle.dry_run,
                    lock.lifecycle.event_tx.clone(),
                )
            };

            cloud_sync_daemon::run_sync_all_backends(
                &watch_dir,
                &state_dir,
                &backends,
                &gitignore,
                cloud_sync_daemon::InProcessSyncOptions {
                    max_concurrency,
                    conflict_policy,
                    dry_run,
                },
                Some(event_tx),
            )
            .await;

            let mut lock = state.lock().await;
            lock.lifecycle.syncing = false;
        }
    });
}

// ---------------------------------------------------------------------------
// Application Entrypoint
// ---------------------------------------------------------------------------

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let mut cmd = std::process::Command::new("taskkill");
        cmd.args(["/F", "/IM", "cloud_sync_daemon.exe"])
            .creation_flags(CREATE_NO_WINDOW);
        let _ = cmd.output();
    }

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        // Desktop auto-launch initialization (only in release builds outside target directory)
        #[cfg(not(debug_assertions))]
        {
            if let Ok(current_exe) = std::env::current_exe() {
                let exe_str = current_exe.to_string_lossy();
                if !exe_str.contains(r"\target\") {
                    if let Ok(auto_start) = auto_launch::AutoLaunchBuilder::new()
                        .set_app_name("Cloud Sync")
                        .set_app_path(&exe_str)
                        .build()
                    {
                        let _ = auto_start.enable();
                    }
                }
            }
        }

        // Spawn desktop background Axum HTTP UI server
        tauri::async_runtime::spawn(async {
            if let Err(e) = cloud_sync_ui::start_ui_server().await {
                eprintln!("Axum background server error: {}", e);
            }
        });
    }

    #[allow(unused_mut)]
    let mut builder = tauri::Builder::default();

    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        builder = builder.plugin(tauri_plugin_shell::init());
    }

    let app = builder
        .setup(|app| {
            // Resolve directories for in-process sync engine
            let app_data_dir = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| PathBuf::from("."));
            let watch_dir = app_data_dir.join("watched_folder");
            let state_dir = app_data_dir.join("sync_state");
            let config_file = if std::path::Path::new("private_config.toml").exists() {
                "private_config.toml".to_string()
            } else if std::path::Path::new("config.toml").exists() {
                "config.toml".to_string()
            } else {
                app_data_dir
                    .join("config.toml")
                    .to_string_lossy()
                    .to_string()
            };

            let in_process_state = tauri::async_runtime::block_on(create_in_process_state(
                watch_dir,
                state_dir.clone(),
                config_file.clone(),
            ));
            app.manage(in_process_state.clone());

            let (shutdown_tx, _) = tokio::sync::mpsc::channel(1);
            let in_proc_client =
                client::InProcessDaemonClient::new(in_process_state.clone(), shutdown_tx);
            let daemon_client: commands::DaemonClientHandle =
                Arc::new(client::CompositeDaemonClient::new(
                    cloud_sync_ui::get_daemon_control_addr(),
                    Some(in_proc_client),
                ));
            app.manage(daemon_client);

            #[cfg(not(any(target_os = "android", target_os = "ios")))]
            let has_sidecar = {
                use tauri_plugin_shell::ShellExt;
                let mut spawned = false;
                if let Ok(sidecar) = app.shell().sidecar("cloud_sync_daemon") {
                    let log_path_str = app_data_dir
                        .join("daemon.log")
                        .to_string_lossy()
                        .to_string();
                    let state_path_str = state_dir.to_string_lossy().to_string();
                    match sidecar
                        .args([
                            &config_file,
                            "--log-file",
                            &log_path_str,
                            "--state-dir",
                            &state_path_str,
                        ])
                        .spawn()
                    {
                        Ok((mut rx, _child)) => {
                            spawned = true;
                            tauri::async_runtime::spawn(async move {
                                while let Some(event) = rx.recv().await {
                                    match event {
                                        tauri_plugin_shell::process::CommandEvent::Stdout(line) => {
                                            println!(
                                                "[Daemon] {}",
                                                String::from_utf8_lossy(&line).trim_end()
                                            );
                                        }
                                        tauri_plugin_shell::process::CommandEvent::Stderr(line) => {
                                            eprintln!(
                                                "[Daemon Error] {}",
                                                String::from_utf8_lossy(&line).trim_end()
                                            );
                                        }
                                        _ => {}
                                    }
                                }
                            });
                        }
                        Err(e) => {
                            eprintln!("Failed to spawn cloud_sync_daemon sidecar: {}", e);
                        }
                    }
                }
                spawned
            };

            #[cfg(any(target_os = "android", target_os = "ios"))]
            let has_sidecar = false;

            if !has_sidecar {
                // On mobile or standalone in-process runs, start periodic background synchronization
                spawn_periodic_sync_worker(in_process_state, 30);
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::status,
            commands::sync,
            commands::pause,
            commands::resume,
            commands::stop,
            commands::start,
            commands::reload,
            commands::conflicts,
            commands::resolve_conflict,
            commands::get_config,
            commands::save_config,
            commands::list_directory,
            commands::create_directory,
            commands::logs,
            commands::verify_sync,
            commands::scan_duplicates,
            commands::get_storage_analytics,
            commands::get_remote_tree,
            commands::preview_sync,
            commands::list_trash_versions,
            commands::restore_trash_version,
            commands::transfer_cloud_to_cloud,
            commands::create_cloud_snapshot,
            commands::list_cloud_snapshots,
            commands::restore_cloud_snapshot,
            photos::photos_get_config,
            photos::photos_save_config,
            photos::photos_sync,
            photos::photos_get_timeline,
            photos::photos_get_albums,
            photos::photos_create_album,
            photos::photos_add_to_album,
            photos::photos_toggle_favorite,
            photos::photos_search,
            photos::photos_get_stats
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application");

    app.run(|_app_handle, _event| {
        #[cfg(target_os = "windows")]
        if let tauri::RunEvent::Exit | tauri::RunEvent::ExitRequested { .. } = _event {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x08000000;
            let mut cmd = std::process::Command::new("taskkill");
            cmd.args(["/F", "/IM", "cloud_sync_daemon.exe"])
                .creation_flags(CREATE_NO_WINDOW);
            let _ = cmd.output();
        }
    });
}
