use axum::{
    extract::{Json, Query},
    http::StatusCode,
    response::IntoResponse,
};
use cloud_sync_photos::{PhotosConfig, PhotosService};
use serde::Deserialize;
use serde_json::json;

pub use cloud_sync_photos::{get_photos_catalog_path, get_photos_config_path};

pub async fn api_photos_get_config() -> impl IntoResponse {
    match PhotosService::get_config() {
        Ok(c) => Json(json!(c)).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e })),
        )
            .into_response(),
    }
}

pub async fn api_photos_save_config(Json(config): Json<PhotosConfig>) -> impl IntoResponse {
    match PhotosService::save_config(config.clone()).await {
        Ok(()) => Json(json!({ "status": "saved", "config": config })).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e })),
        )
            .into_response(),
    }
}

pub async fn api_photos_sync() -> impl IntoResponse {
    match PhotosService::sync().await {
        Ok(res) => Json(json!(res)).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e })),
        )
            .into_response(),
    }
}

pub async fn api_photos_get_timeline() -> impl IntoResponse {
    match PhotosService::get_timeline().await {
        Ok(timeline) => Json(json!(timeline)).into_response(),
        Err(_) => Json(json!([])).into_response(),
    }
}

pub async fn api_photos_get_albums() -> impl IntoResponse {
    match PhotosService::get_albums().await {
        Ok(albums) => Json(json!(albums)).into_response(),
        Err(_) => Json(json!([])).into_response(),
    }
}

#[derive(Deserialize)]
pub struct CreateAlbumRequest {
    pub name: String,
    pub description: Option<String>,
}

pub async fn api_photos_create_album(Json(payload): Json<CreateAlbumRequest>) -> impl IntoResponse {
    match PhotosService::create_album(payload.name, payload.description).await {
        Ok(id) => Json(json!({ "album_id": id })).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
pub struct AddToAlbumRequest {
    pub album_id: String,
    pub item_ids: Vec<String>,
}

pub async fn api_photos_add_to_album(Json(payload): Json<AddToAlbumRequest>) -> impl IntoResponse {
    match PhotosService::add_to_album(payload.album_id, payload.item_ids).await {
        Ok(ok) => Json(json!({ "success": ok })).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
pub struct ToggleFavoriteRequest {
    pub item_id: String,
}

pub async fn api_photos_toggle_favorite(
    Json(payload): Json<ToggleFavoriteRequest>,
) -> impl IntoResponse {
    match PhotosService::toggle_favorite(payload.item_id).await {
        Ok(status) => Json(json!({ "favorite": status })).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e })),
        )
            .into_response(),
    }
}

#[derive(Deserialize, Default)]
pub struct PhotosSearchQuery {
    pub query: Option<String>,
    pub camera: Option<String>,
    #[serde(default)]
    pub favorite_only: bool,
    pub start_date: Option<String>,
    pub end_date: Option<String>,
}

pub async fn api_photos_search(Query(q): Query<PhotosSearchQuery>) -> impl IntoResponse {
    match PhotosService::search(q.query, q.camera, q.favorite_only, q.start_date, q.end_date).await
    {
        Ok(results) => Json(json!(results)).into_response(),
        Err(_) => Json(json!([])).into_response(),
    }
}

pub async fn api_photos_get_stats() -> impl IntoResponse {
    match PhotosService::get_stats().await {
        Ok(stats) => Json(json!(stats)).into_response(),
        Err(_) => Json(json!({
            "total_photos": 0,
            "total_videos": 0,
            "total_favorites": 0,
            "total_size_bytes": 0,
            "albums_count": 0,
            "last_synced": null
        }))
        .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cloud_sync_photos::organizer::OrganizeStrategy;

    #[tokio::test]
    async fn test_photos_handlers_direct() {
        let temp_dir = std::env::temp_dir().join(format!("test_ui_photos_{}", std::process::id()));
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

        // 1. Get config
        let resp = api_photos_get_config().await.into_response();
        assert_eq!(resp.status(), StatusCode::OK);

        // 2. Save config
        let resp = api_photos_save_config(Json(cfg.clone()))
            .await
            .into_response();
        assert_eq!(resp.status(), StatusCode::OK);

        // 3. Sync
        let resp = api_photos_sync().await.into_response();
        assert_eq!(resp.status(), StatusCode::OK);

        // 4. Timeline
        let resp = api_photos_get_timeline().await.into_response();
        assert_eq!(resp.status(), StatusCode::OK);

        // 5. Albums
        let resp = api_photos_get_albums().await.into_response();
        assert_eq!(resp.status(), StatusCode::OK);

        // 6. Create album
        let resp = api_photos_create_album(Json(CreateAlbumRequest {
            name: "Trip".into(),
            description: Some("Vacation".into()),
        }))
        .await
        .into_response();
        assert_eq!(resp.status(), StatusCode::OK);

        // 7. Add to album
        let resp = api_photos_add_to_album(Json(AddToAlbumRequest {
            album_id: "album_id".into(),
            item_ids: vec!["item1".into()],
        }))
        .await
        .into_response();
        assert_eq!(resp.status(), StatusCode::OK);

        // 8. Toggle favorite
        let resp = api_photos_toggle_favorite(Json(ToggleFavoriteRequest {
            item_id: "item1".into(),
        }))
        .await
        .into_response();
        assert_eq!(resp.status(), StatusCode::OK);

        // 9. Search
        let resp = api_photos_search(Query(PhotosSearchQuery {
            query: Some("photo".into()),
            camera: None,
            favorite_only: false,
            start_date: None,
            end_date: None,
        }))
        .await
        .into_response();
        assert_eq!(resp.status(), StatusCode::OK);

        // 10. Stats
        let resp = api_photos_get_stats().await.into_response();
        assert_eq!(resp.status(), StatusCode::OK);

        std::env::remove_var("CLOUDSYNC_PHOTOS_DIR");
        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
