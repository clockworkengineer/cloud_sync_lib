//! # Cloud Sync Core Engine & Daemon Library
//!
//! Exposes synchronization engines, file watchers, conflict resolvers,
//! configuration management, and storage backend orchestration for both
//! in-process execution (e.g. mobile apps, embedded runtimes) and external
//! standalone daemon processes.

pub mod config;
pub mod control;
pub mod engine;
pub mod utils;
pub mod watcher;

use cloud_sync_lib::{BackendCredentials, BackendRegistry, StorageBackend};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tracing::{error, info};

#[allow(unused_imports)]
use config::{is_provider_enabled, DEFAULT_CONFIG_FILE};

pub const DAEMON_BIND_ADDR: &str = "127.0.0.1:8081";
pub const DEBOUNCE_DELAY_MS: u64 = 150;
pub const RETRY_DELAY_MS: u64 = 500;
pub const MAX_SYNC_ATTEMPTS: u32 = 3;

#[derive(Clone)]
pub struct ActiveBackend {
    pub backend: Arc<dyn StorageBackend>,
    pub policy: cloud_sync_lib::SyncPolicy,
    pub selective_sync: Option<Vec<String>>,
}

/// Manages running process state and coordination locks (SRP).
#[derive(Clone)]
pub struct ProcessLifecycle {
    pub paused: bool,
    pub syncing: bool,
    pub dry_run: bool,
    pub event_tx: tokio::sync::broadcast::Sender<String>,
}

impl ProcessLifecycle {
    pub fn new(event_tx: tokio::sync::broadcast::Sender<String>, dry_run: bool) -> Self {
        Self {
            paused: false,
            syncing: false,
            dry_run,
            event_tx,
        }
    }
}

impl Default for ProcessLifecycle {
    fn default() -> Self {
        let (tx, _rx) = tokio::sync::broadcast::channel(16);
        Self::new(tx, false)
    }
}

/// Manages active storage backends and runtime connection health (SRP).
#[derive(Clone, Default)]
pub struct BackendManager {
    pub backends: Vec<ActiveBackend>,
    pub connection_errors: HashMap<String, String>,
}

impl BackendManager {
    pub fn new(backends: Vec<ActiveBackend>) -> Self {
        Self {
            backends,
            connection_errors: HashMap::new(),
        }
    }

    pub fn active(&self) -> &[ActiveBackend] {
        &self.backends
    }

    pub fn active_names(&self) -> Vec<String> {
        self.backends
            .iter()
            .map(|ab| ab.backend.name().to_string())
            .collect()
    }

    pub fn failed_names(&self) -> Vec<String> {
        self.connection_errors
            .keys()
            .map(|k| {
                if k.starts_with("Encrypted(") && k.ends_with(')') {
                    k["Encrypted(".len()..k.len() - 1].to_string()
                } else {
                    k.clone()
                }
            })
            .collect()
    }

    pub fn record_error(&mut self, backend_name: &str, err: String) {
        self.connection_errors.insert(backend_name.to_string(), err);
    }

    pub fn clear_error(&mut self, backend_name: &str) {
        self.connection_errors.remove(backend_name);
    }
}

/// Manages local workspace paths, logs, and filesystem ignore rules (SRP).
#[derive(Clone)]
pub struct WorkspaceContext {
    pub watch_dir: PathBuf,
    pub state_dir: PathBuf,
    pub config_file: String,
    pub log_file: String,
    pub gitignore: cloud_sync_lib::SyncIgnore,
    pub exclude: Option<Vec<String>>,
}

impl WorkspaceContext {
    pub fn new(
        watch_dir: PathBuf,
        state_dir: PathBuf,
        config_file: String,
        log_file: String,
        gitignore: cloud_sync_lib::SyncIgnore,
        exclude: Option<Vec<String>>,
    ) -> Self {
        Self {
            watch_dir,
            state_dir,
            config_file,
            log_file,
            gitignore,
            exclude,
        }
    }

    pub fn clean_watch_dir(&self) -> String {
        let watch_dir_str = self.watch_dir.to_string_lossy().to_string();
        if let Some(stripped) = watch_dir_str.strip_prefix(r"\\?\") {
            stripped.to_string()
        } else {
            watch_dir_str
        }
    }
}

/// Internal state of the synchronization runtime composed of single-responsibility domain services (SRP).
pub struct DaemonState {
    pub lifecycle: ProcessLifecycle,
    pub backends: BackendManager,
    pub workspace: WorkspaceContext,
    pub conflict_manager: crate::engine::conflict::ConflictManager,
    pub conflict_policy: cloud_sync_lib::ConflictPolicy,
    pub upload_limiter: Option<cloud_sync_lib::rate_limit::TokenBucket>,
    pub download_limiter: Option<cloud_sync_lib::rate_limit::TokenBucket>,
    pub max_concurrency: usize,
    pub ui_addr: Option<String>,
}

impl DaemonState {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        lifecycle: ProcessLifecycle,
        backends: BackendManager,
        workspace: WorkspaceContext,
        conflict_manager: crate::engine::conflict::ConflictManager,
        conflict_policy: cloud_sync_lib::ConflictPolicy,
        upload_limiter: Option<cloud_sync_lib::rate_limit::TokenBucket>,
        download_limiter: Option<cloud_sync_lib::rate_limit::TokenBucket>,
        max_concurrency: usize,
        ui_addr: Option<String>,
    ) -> Self {
        Self {
            lifecycle,
            backends,
            workspace,
            conflict_manager,
            conflict_policy,
            upload_limiter,
            download_limiter,
            max_concurrency,
            ui_addr,
        }
    }
}

impl Default for DaemonState {
    fn default() -> Self {
        let temp = std::env::temp_dir();
        Self::new(
            ProcessLifecycle::default(),
            BackendManager::default(),
            WorkspaceContext::new(
                temp.clone(),
                temp,
                String::new(),
                String::new(),
                cloud_sync_lib::SyncIgnore::empty(),
                None,
            ),
            crate::engine::conflict::ConflictManager::new(),
            cloud_sync_lib::ConflictPolicy::default(),
            None,
            None,
            4,
            None,
        )
    }
}

#[allow(dead_code)]
pub fn try_add_backend(
    backends: &mut Vec<ActiveBackend>,
    creds_option: Option<BackendCredentials>,
    sim_root: PathBuf,
    upload_limiter: Option<cloud_sync_lib::rate_limit::TokenBucket>,
    download_limiter: Option<cloud_sync_lib::rate_limit::TokenBucket>,
) {
    if let Some(creds) = creds_option {
        let sync_mode = creds.sync_mode();
        let selective_sync = creds.selective_sync();

        let backend =
            BackendRegistry::build_wrapped(creds, sim_root, upload_limiter, download_limiter);

        backends.push(ActiveBackend {
            backend,
            policy: cloud_sync_lib::SyncPolicy::new(sync_mode),
            selective_sync,
        });
    }
}

/// Builds the active storage backends and configures their rate limiters using `AppConfig::enabled_credentials` (OCP).
pub fn build_backends(
    config: &config::AppConfig,
    upload_limiter: Option<cloud_sync_lib::rate_limit::TokenBucket>,
    download_limiter: Option<cloud_sync_lib::rate_limit::TokenBucket>,
) -> Vec<ActiveBackend> {
    let mut backends: Vec<ActiveBackend> = Vec::new();
    for (creds, sim_root) in config.enabled_credentials() {
        try_add_backend(
            &mut backends,
            Some(creds),
            sim_root,
            upload_limiter.clone(),
            download_limiter.clone(),
        );
    }
    backends
}

/// Configuration options for executing synchronization cycles in-process.
#[derive(Clone, Copy, Debug)]
pub struct InProcessSyncOptions {
    pub max_concurrency: usize,
    pub conflict_policy: cloud_sync_lib::ConflictPolicy,
    pub dry_run: bool,
}

impl Default for InProcessSyncOptions {
    fn default() -> Self {
        Self {
            max_concurrency: 4,
            conflict_policy: cloud_sync_lib::ConflictPolicy::RenameLocal,
            dry_run: false,
        }
    }
}

/// Runs a single complete synchronization cycle across all active backends in-process.
pub async fn run_sync_all_backends(
    watch_dir: &Path,
    state_dir: &Path,
    backends: &[ActiveBackend],
    gitignore: &cloud_sync_lib::SyncIgnore,
    options: InProcessSyncOptions,
    event_tx: Option<tokio::sync::broadcast::Sender<String>>,
) {
    for active_backend in backends {
        let safe_name = active_backend
            .backend
            .name()
            .to_lowercase()
            .replace(' ', "_");
        let state_file_path =
            engine::resolve_state_file_path(state_dir, watch_dir, &safe_name).await;
        info!(
            "In-process sync: Starting backend {}",
            active_backend.backend.name()
        );

        if let Err(e) = engine::sync_bidirectional(
            watch_dir,
            active_backend.backend.clone(),
            active_backend.policy,
            &state_file_path,
            gitignore,
            options.max_concurrency,
            options.conflict_policy,
            options.dry_run,
            active_backend.selective_sync.clone(),
            event_tx.clone(),
        )
        .await
        {
            error!(
                "In-process sync failed for backend '{}': {}",
                active_backend.backend.name(),
                e
            );
        }
    }
}
