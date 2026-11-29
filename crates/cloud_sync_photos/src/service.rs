//! Global Photos service managing state and high-level operations for UI and Tauri runtimes.

use crate::config::instantiate_backend;
use crate::models::SearchFilter;
use crate::{
    Album, LibraryStats, MediaItem, PhotoLibrary, PhotoSyncResult, PhotosConfig, TimelineGroup,
};
use chrono::{NaiveDate, TimeZone, Utc};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::Mutex;

/// Global cached photo library reference.
static PHOTO_LIBRARY: Mutex<Option<Arc<PhotoLibrary>>> = Mutex::const_new(None);

/// Resolves the storage path for photos configuration.
pub fn get_photos_config_path() -> PathBuf {
    #[cfg(target_os = "android")]
    {
        let base = PathBuf::from("/data/user/0/com.cloudsync.app/files");
        if base.exists() {
            return base.join("photos_config.toml");
        }
    }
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

/// Resolves the storage path for the local photo catalog index.
pub fn get_photos_catalog_path() -> PathBuf {
    #[cfg(target_os = "android")]
    {
        let base = PathBuf::from("/data/user/0/com.cloudsync.app/files");
        if base.exists() {
            return base.join("photos_catalog.json");
        }
    }
    PathBuf::from("photos_catalog.json")
}

/// Helper to get or initialize the active PhotoLibrary.
pub async fn get_or_init_photo_library(config: &PhotosConfig) -> Result<Arc<PhotoLibrary>, String> {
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

/// Resets the global cached photo library instance.
pub async fn reset_photo_library() {
    let mut lock = PHOTO_LIBRARY.lock().await;
    *lock = None;
}

/// Unified service layer for Photos operations.
pub struct PhotosService;

impl PhotosService {
    /// Loads or creates default PhotosConfig.
    pub fn get_config() -> Result<PhotosConfig, String> {
        let path = get_photos_config_path();
        if path.exists() {
            PhotosConfig::load_from_file(&path)
        } else {
            let def = PhotosConfig::default();
            let _ = def.save_to_file(&path);
            Ok(def)
        }
    }

    /// Saves PhotosConfig and resets cached library instance.
    pub async fn save_config(config: PhotosConfig) -> Result<(), String> {
        let path = get_photos_config_path();
        config.save_to_file(&path)?;
        reset_photo_library().await;
        Ok(())
    }

    /// Synchronizes the configured source directory to cloud storage.
    pub async fn sync() -> Result<PhotoSyncResult, String> {
        let config = Self::get_config()?;
        let library = get_or_init_photo_library(&config).await?;
        let source = PathBuf::from(&config.source_folder);
        if !source.exists() {
            return Err(format!(
                "Source photos folder does not exist: {}. On Android, verify DCIM access or camera permissions.",
                config.source_folder
            ));
        }
        library.sync_folder(&source).await
    }

    /// Fetches library statistics.
    pub async fn get_stats() -> Result<LibraryStats, String> {
        let config = Self::get_config()?;
        let library = get_or_init_photo_library(&config).await?;
        Ok(library.get_stats().await)
    }

    /// Retrieves chronological timeline groups.
    pub async fn get_timeline() -> Result<Vec<TimelineGroup>, String> {
        let config = Self::get_config()?;
        let library = get_or_init_photo_library(&config).await?;
        Ok(library.get_timeline().await)
    }

    /// Retrieves all virtual albums.
    pub async fn get_albums() -> Result<Vec<Album>, String> {
        let config = Self::get_config()?;
        let library = get_or_init_photo_library(&config).await?;
        let cat = library.catalog();
        let cat_lock = cat.read().await;
        Ok(cat_lock.albums.values().cloned().collect())
    }

    /// Creates a new virtual album.
    pub async fn create_album(name: String, description: Option<String>) -> Result<String, String> {
        let config = Self::get_config()?;
        let library = get_or_init_photo_library(&config).await?;
        Ok(library.create_album(name, description).await)
    }

    /// Adds items to an album.
    pub async fn add_to_album(album_id: String, item_ids: Vec<String>) -> Result<bool, String> {
        let config = Self::get_config()?;
        let library = get_or_init_photo_library(&config).await?;
        Ok(library.add_to_album(&album_id, &item_ids).await)
    }

    /// Toggles favorite status on a media item.
    pub async fn toggle_favorite(item_id: String) -> Result<Option<bool>, String> {
        let config = Self::get_config()?;
        let library = get_or_init_photo_library(&config).await?;
        Ok(library.toggle_favorite(&item_id).await)
    }

    /// Searches the media catalog matching the given criteria.
    pub async fn search(
        query: Option<String>,
        camera: Option<String>,
        favorite_only: bool,
        start_date: Option<String>,
        end_date: Option<String>,
    ) -> Result<Vec<MediaItem>, String> {
        let config = Self::get_config()?;
        let library = get_or_init_photo_library(&config).await?;

        let mut filter = SearchFilter {
            query,
            camera_model: camera,
            favorite_only,
            ..Default::default()
        };
        if let Some(ref s) = start_date {
            if let Ok(d) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
                filter.start_date = Some(Utc.from_utc_datetime(&d.and_hms_opt(0, 0, 0).unwrap()));
            }
        }
        if let Some(ref e) = end_date {
            if let Ok(d) = NaiveDate::parse_from_str(e, "%Y-%m-%d") {
                filter.end_date = Some(Utc.from_utc_datetime(&d.and_hms_opt(23, 59, 59).unwrap()));
            }
        }

        Ok(library.search(&filter).await)
    }
}
