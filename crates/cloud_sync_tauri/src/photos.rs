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
    use cloud_sync_photos::organizer::OrganizeStrategy;

    #[test]
    fn test_paths_default() {
        let p_cfg = get_photos_config_path();
        assert!(p_cfg.to_string_lossy().contains("photos_config.toml"));

        let p_cat = get_photos_catalog_path();
        assert!(p_cat.to_string_lossy().contains("photos_catalog.json"));
    }

    #[tokio::test]
    async fn test_photos_tauri_commands() {
        let temp_dir =
            std::env::temp_dir().join(format!("test_tauri_photos_{}", std::process::id()));
        let src_dir = temp_dir.join("src");
        let dest_dir = temp_dir.join("dest");
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::create_dir_all(&dest_dir).unwrap();

        std::env::set_var("CLOUDSYNC_PHOTOS_DIR", &temp_dir);

        let mut cfg = PhotosConfig {
            source_folder: src_dir.to_str().unwrap().to_string(),
            destination_folder: "photos".to_string(),
            destination_provider: "local".to_string(),
            strategy: OrganizeStrategy::Flat,
            ..Default::default()
        };
        cfg.provider_settings
            .insert("root".to_string(), dest_dir.to_str().unwrap().to_string());
        cfg.save_to_file(&temp_dir.join("photos_config.toml"))
            .unwrap();

        assert!(photos_get_config().await.is_ok());
        assert!(photos_save_config(cfg.clone()).await.is_ok());
        assert!(photos_sync().await.is_ok());
        assert!(photos_get_timeline().await.is_ok());
        assert!(photos_get_albums().await.is_ok());
        assert!(photos_create_album("Album".into(), None).await.is_ok());
        assert!(photos_add_to_album("Album".into(), vec![]).await.is_ok());
        assert!(photos_toggle_favorite("id".into()).await.is_ok());
        assert!(photos_search(None, None, false, None, None).await.is_ok());
        assert!(photos_get_stats().await.is_ok());

        std::env::remove_var("CLOUDSYNC_PHOTOS_DIR");
        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
