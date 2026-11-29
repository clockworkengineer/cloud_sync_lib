//! Tauri IPC commands for Google Photos equivalence (Android & Desktop).

use cloud_sync_photos::{
    Album, LibraryStats, MediaItem, PhotoSyncResult, PhotosConfig, PhotosService, TimelineGroup,
};

pub use cloud_sync_photos::{get_photos_catalog_path, get_photos_config_path};

#[tauri::command]
pub async fn photos_get_config() -> Result<PhotosConfig, String> {
    PhotosService::get_config()
}

#[tauri::command]
pub async fn photos_save_config(config: PhotosConfig) -> Result<serde_json::Value, String> {
    PhotosService::save_config(config.clone()).await?;
    Ok(serde_json::json!({ "status": "saved", "config": config }))
}

#[tauri::command]
pub async fn photos_sync() -> Result<PhotoSyncResult, String> {
    PhotosService::sync().await
}

#[tauri::command]
pub async fn photos_get_timeline() -> Result<Vec<TimelineGroup>, String> {
    PhotosService::get_timeline().await
}

#[tauri::command]
pub async fn photos_get_albums() -> Result<Vec<Album>, String> {
    PhotosService::get_albums().await
}

#[tauri::command]
pub async fn photos_create_album(
    name: String,
    description: Option<String>,
) -> Result<String, String> {
    PhotosService::create_album(name, description).await
}

#[tauri::command]
pub async fn photos_add_to_album(album_id: String, item_ids: Vec<String>) -> Result<bool, String> {
    PhotosService::add_to_album(album_id, item_ids).await
}

#[tauri::command]
pub async fn photos_toggle_favorite(item_id: String) -> Result<Option<bool>, String> {
    PhotosService::toggle_favorite(item_id).await
}

#[tauri::command]
pub async fn photos_search(
    query: Option<String>,
    camera: Option<String>,
    favorite_only: bool,
    start_date: Option<String>,
    end_date: Option<String>,
) -> Result<Vec<MediaItem>, String> {
    PhotosService::search(query, camera, favorite_only, start_date, end_date).await
}

#[tauri::command]
pub async fn photos_get_stats() -> Result<LibraryStats, String> {
    PhotosService::get_stats().await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_paths_default() {
        let p_cfg = get_photos_config_path();
        assert!(p_cfg.to_string_lossy().contains("photos_config.toml"));

        let p_cat = get_photos_catalog_path();
        assert!(p_cat.to_string_lossy().contains("photos_catalog.json"));
    }
}
