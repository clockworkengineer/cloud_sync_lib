//! # Cloud Sync UI Library
//!
//! Exposes the Axum HTTP API server logic for integration into other runtimes (like Tauri).

pub mod client;
pub mod handlers;
pub mod parser;
pub mod photos_handlers;

pub use client::{
    DaemonClientError, DaemonClientPort, DaemonConflictPort, DaemonLifecyclePort,
    DaemonRawCommandPort, DaemonTelemetryPort, MockDaemonClient, TcpDaemonClient,
};
pub use handlers::get_offline_log_path;

use axum::{
    routing::{get, post},
    Router,
};
use std::sync::Arc;
use tower_http::cors::CorsLayer;

use handlers::{
    api_analytics, api_browse, api_clear, api_conflicts, api_dedupe, api_events, api_get_config,
    api_logs, api_mkdir, api_pause, api_reload, api_resolve_conflict, api_resume, api_save_config,
    api_snapshots_create, api_snapshots_list, api_start, api_status, api_stop, api_sync,
    api_sync_plan, api_transfer, api_trash_list, api_trash_restore, api_tree, api_verify,
    serve_index,
};
use photos_handlers::{
    api_photos_add_to_album, api_photos_create_album, api_photos_get_albums, api_photos_get_config,
    api_photos_get_stats, api_photos_get_timeline, api_photos_save_config, api_photos_search,
    api_photos_sync, api_photos_toggle_favorite,
};

pub const UI_BIND_ADDR: &str = "127.0.0.1:8082";
pub const DAEMON_CONTROL_ADDR: &str = "127.0.0.1:8081";
pub const DAEMON_SPAWN_DELAY_MS: u64 = 1500;
pub const DEFAULT_CONFIG_FILE: &str = "config.toml";
pub const PRIVATE_CONFIG_FILE: &str = "private_config.toml";

/// Returns the configured UI bind address, checking `CLOUDSYNC_UI_ADDR` env var first.
pub fn get_ui_bind_addr() -> String {
    std::env::var("CLOUDSYNC_UI_ADDR").unwrap_or_else(|_| UI_BIND_ADDR.to_string())
}

/// Returns the configured Daemon control socket address, checking `CLOUDSYNC_DAEMON_ADDR` env var first.
pub fn get_daemon_control_addr() -> String {
    std::env::var("CLOUDSYNC_DAEMON_ADDR").unwrap_or_else(|_| DAEMON_CONTROL_ADDR.to_string())
}

/// Builds an Axum router injected with the provided daemon client gateway port.
pub fn build_router(client: Arc<dyn DaemonClientPort>) -> Router {
    build_router_with_fs(client, Arc::new(cloud_sync_core::RealFileSystem))
}

/// Builds an Axum router injected with daemon client and filesystem port (DIP & IoC).
pub fn build_router_with_fs(
    client: Arc<dyn DaemonClientPort>,
    fs: Arc<dyn cloud_sync_core::FileSystem>,
) -> Router {
    Router::new()
        .route("/", get(serve_index))
        .route("/api/status", get(api_status))
        .route("/api/logs", get(api_logs))
        .route("/api/events", get(api_events))
        .route("/api/start", post(api_start))
        .route("/api/pause", post(api_pause))
        .route("/api/resume", post(api_resume))
        .route("/api/sync", post(api_sync))
        .route("/api/sync/execute", post(api_sync))
        .route("/api/reload", post(api_reload))
        .route("/api/stop", post(api_stop))
        .route("/api/clear", post(api_clear))
        .route("/api/conflicts", get(api_conflicts))
        .route("/api/conflicts/resolve", post(api_resolve_conflict))
        .route("/api/config", get(api_get_config).post(api_save_config))
        .route("/api/browse", get(api_browse))
        .route("/api/mkdir", post(api_mkdir))
        .route("/api/transfer", post(api_transfer))
        .route("/api/sync/plan", get(api_sync_plan))
        .route("/api/verify", get(api_verify))
        .route("/api/dedupe", get(api_dedupe))
        .route("/api/analytics", get(api_analytics))
        .route("/api/tree", get(api_tree))
        .route("/api/trash", get(api_trash_list))
        .route("/api/trash/restore", post(api_trash_restore))
        .route("/api/snapshots", get(api_snapshots_list))
        .route("/api/snapshots/create", post(api_snapshots_create))
        .route(
            "/api/photos/config",
            get(api_photos_get_config).post(api_photos_save_config),
        )
        .route("/api/photos/sync", post(api_photos_sync))
        .route("/api/photos/timeline", get(api_photos_get_timeline))
        .route(
            "/api/photos/albums",
            get(api_photos_get_albums).post(api_photos_create_album),
        )
        .route("/api/photos/albums/add", post(api_photos_add_to_album))
        .route("/api/photos/favorite", post(api_photos_toggle_favorite))
        .route("/api/photos/search", get(api_photos_search))
        .route("/api/photos/stats", get(api_photos_get_stats))
        .layer(axum::Extension(fs))
        .layer(CorsLayer::permissive())
        .with_state(client)
}

/// Starts the Axum HTTP UI server on the configured address.
pub async fn start_ui_server() -> Result<(), std::io::Error> {
    let client = Arc::new(TcpDaemonClient::new(get_daemon_control_addr()));
    let router = build_router(client);

    let bind_addr = get_ui_bind_addr();
    let listener = tokio::net::TcpListener::bind(&bind_addr).await?;
    println!("Decoupled UI server is running on http://{}", bind_addr);

    axum::serve(listener, router).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_addresses_default() {
        assert_eq!(get_ui_bind_addr(), UI_BIND_ADDR);
        assert_eq!(get_daemon_control_addr(), DAEMON_CONTROL_ADDR);
    }

    #[test]
    fn test_build_router() {
        let client = Arc::new(MockDaemonClient::new(|_| Ok("ok".into())));
        let router = build_router(client);
        // Ensure router is successfully created and has layers attached
        drop(router);
    }
}
