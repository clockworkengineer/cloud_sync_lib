use axum::{
    extract::{Json, Query},
    http::StatusCode,
    response::IntoResponse,
};
use chrono::{NaiveDate, TimeZone, Utc};
use cloud_sync_photos::config::instantiate_backend;
use cloud_sync_photos::models::SearchFilter;
use cloud_sync_photos::{
    Album, PhotoLibrary, PhotosConfig,
};
use serde::Deserialize;
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::Mutex;

static PHOTO_LIBRARY: Mutex<Option<Arc<PhotoLibrary>>> = Mutex::const_new(None);

pub fn get_photos_config_path() -> PathBuf {
    if let Ok(dir) = std::env::var("CLOUDSYNC_PHOTOS_DIR") {
        PathBuf::from(dir).join("photos_config.toml")
    } else if PathBuf::from("photos_config.toml").exists() {
        PathBuf::from("photos_config.toml")
    } else {
        let base = std::env::var("APPDATA")
            .map(PathBuf::from)
            .or_else(|_| std::env::var("HOME").map(PathBuf::from))
            .unwrap_or_else(|_| PathBuf::from("."));
        base.join("Cloud Sync").join("photos_config.toml")
    }
}

pub fn get_photos_catalog_path() -> PathBuf {
    PathBuf::from("photos_catalog.json")
}

async fn get_or_init_photo_library(config: &PhotosConfig) -> Result<Arc<PhotoLibrary>, String> {
    let mut lock = PHOTO_LIBRARY.lock().await;
    if let Some(ref lib) = *lock {
        return Ok(lib.clone());
    }

    let backend =
        instantiate_backend(&config.destination_provider, &config.provider_settings).await?;
    let catalog_path = get_photos_catalog_path();
    let library = Arc::new(
        PhotoLibrary::new(
            backend,
            &config.destination_folder,
            catalog_path,
            config.strategy,
        )
        .await?,
    );

    *lock = Some(library.clone());
    Ok(library)
}

pub async fn api_photos_get_config() -> impl IntoResponse {
    let path = get_photos_config_path();
    let cfg = if path.exists() {
        PhotosConfig::load_from_file(&path)
    } else {
        let def = PhotosConfig::default();
        let _ = def.save_to_file(&path);
        Ok(def)
    };

    match cfg {
        Ok(c) => Json(json!(c)).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e })),
        )
            .into_response(),
    }
}

pub async fn api_photos_save_config(Json(config): Json<PhotosConfig>) -> impl IntoResponse {
    let path = get_photos_config_path();
    if let Err(e) = config.save_to_file(&path) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e })),
        )
            .into_response();
    }

    let mut lock = PHOTO_LIBRARY.lock().await;
    *lock = None;

    Json(json!({ "status": "saved", "config": config })).into_response()
}

pub async fn api_photos_sync() -> impl IntoResponse {
    let path = get_photos_config_path();
    let config = match PhotosConfig::load_from_file(&path) {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": format!("Could not load photos config: {}", e) })),
            )
                .into_response()
        }
    };

    let library = match get_or_init_photo_library(&config).await {
        Ok(l) => l,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": format!("Could not initialize photo library: {}", e) })),
            )
                .into_response()
        }
    };

    let source = PathBuf::from(&config.source_folder);
    if !source.exists() {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": format!("Source folder does not exist: {}", config.source_folder) })),
        )
            .into_response();
    }

    match library.sync_folder(&source).await {
        Ok(res) => Json(json!(res)).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e })),
        )
            .into_response(),
    }
}

pub async fn api_photos_get_timeline() -> impl IntoResponse {
    let path = get_photos_config_path();
    let config = PhotosConfig::load_from_file(&path).unwrap_or_default();
    match get_or_init_photo_library(&config).await {
        Ok(lib) => {
            let timeline = lib.get_timeline().await;
            Json(json!(timeline)).into_response()
        }
        Err(_) => Json(json!([])).into_response(),
    }
}

pub async fn api_photos_get_albums() -> impl IntoResponse {
    let path = get_photos_config_path();
    let config = PhotosConfig::load_from_file(&path).unwrap_or_default();
    match get_or_init_photo_library(&config).await {
        Ok(lib) => {
            let cat = lib.catalog();
            let cat_lock = cat.read().await;
            let albums: Vec<Album> = cat_lock.albums.values().cloned().collect();
            Json(json!(albums)).into_response()
        }
        Err(_) => Json(json!([])).into_response(),
    }
}

#[derive(Deserialize)]
pub struct CreateAlbumRequest {
    pub name: String,
    pub description: Option<String>,
}

pub async fn api_photos_create_album(Json(payload): Json<CreateAlbumRequest>) -> impl IntoResponse {
    let path = get_photos_config_path();
    let config = PhotosConfig::load_from_file(&path).unwrap_or_default();
    match get_or_init_photo_library(&config).await {
        Ok(lib) => {
            let id = lib.create_album(payload.name, payload.description).await;
            Json(json!({ "album_id": id })).into_response()
        }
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
    let path = get_photos_config_path();
    let config = PhotosConfig::load_from_file(&path).unwrap_or_default();
    match get_or_init_photo_library(&config).await {
        Ok(lib) => {
            let ok = lib.add_to_album(&payload.album_id, &payload.item_ids).await;
            Json(json!({ "success": ok })).into_response()
        }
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

pub async fn api_photos_toggle_favorite(Json(payload): Json<ToggleFavoriteRequest>) -> impl IntoResponse {
    let path = get_photos_config_path();
    let config = PhotosConfig::load_from_file(&path).unwrap_or_default();
    match get_or_init_photo_library(&config).await {
        Ok(lib) => {
            let status = lib.toggle_favorite(&payload.item_id).await;
            Json(json!({ "favorite": status })).into_response()
        }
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
    let path = get_photos_config_path();
    let config = PhotosConfig::load_from_file(&path).unwrap_or_default();
    match get_or_init_photo_library(&config).await {
        Ok(lib) => {
            let mut filter = SearchFilter {
                query: q.query,
                camera_model: q.camera,
                favorite_only: q.favorite_only,
                ..Default::default()
            };
            if let Some(ref s) = q.start_date {
                if let Ok(d) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
                    filter.start_date = Some(Utc.from_utc_datetime(&d.and_hms_opt(0, 0, 0).unwrap()));
                }
            }
            if let Some(ref e) = q.end_date {
                if let Ok(d) = NaiveDate::parse_from_str(e, "%Y-%m-%d") {
                    filter.end_date = Some(Utc.from_utc_datetime(&d.and_hms_opt(23, 59, 59).unwrap()));
                }
            }
            let results = lib.search(&filter).await;
            Json(json!(results)).into_response()
        }
        Err(_) => Json(json!([])).into_response(),
    }
}

pub async fn api_photos_get_stats() -> impl IntoResponse {
    let path = get_photos_config_path();
    let config = PhotosConfig::load_from_file(&path).unwrap_or_default();
    match get_or_init_photo_library(&config).await {
        Ok(lib) => {
            let stats = lib.get_stats().await;
            Json(json!(stats)).into_response()
        }
        Err(_) => Json(json!({
            "total_photos": 0,
            "total_videos": 0,
            "total_favorites": 0,
            "total_size_bytes": 0,
            "albums_count": 0,
            "last_synced": null
        })).into_response(),
    }
}
