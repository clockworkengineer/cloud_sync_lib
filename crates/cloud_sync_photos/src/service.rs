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

/// Injectable port for Photos operations (Dependency Inversion & IoC).
#[async_trait::async_trait]
pub trait PhotosServicePort: Send + Sync {
    fn get_config(&self) -> Result<PhotosConfig, String>;
    async fn save_config(&self, config: PhotosConfig) -> Result<(), String>;
    async fn sync(&self) -> Result<PhotoSyncResult, String>;
    async fn get_stats(&self) -> Result<LibraryStats, String>;
    async fn get_timeline(&self) -> Result<Vec<TimelineGroup>, String>;
    async fn get_albums(&self) -> Result<Vec<Album>, String>;
    async fn create_album(
        &self,
        name: String,
        description: Option<String>,
    ) -> Result<String, String>;
    async fn add_to_album(&self, album_id: String, item_ids: Vec<String>) -> Result<bool, String>;
    async fn toggle_favorite(&self, item_id: String) -> Result<Option<bool>, String>;
    async fn search(
        &self,
        query: Option<String>,
        camera: Option<String>,
        favorite_only: bool,
        start_date: Option<String>,
        end_date: Option<String>,
    ) -> Result<Vec<MediaItem>, String>;
}

/// Default stateful implementation of [`PhotosServicePort`].
#[derive(Default, Clone)]
pub struct DefaultPhotosService {
    library: Arc<Mutex<Option<Arc<PhotoLibrary>>>>,
}

impl DefaultPhotosService {
    pub fn new() -> Self {
        Self {
            library: Arc::new(Mutex::new(None)),
        }
    }

    async fn get_or_init(&self, config: &PhotosConfig) -> Result<Arc<PhotoLibrary>, String> {
        let mut lock = self.library.lock().await;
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

    pub async fn reset(&self) {
        let mut lock = self.library.lock().await;
        *lock = None;
    }
}

#[async_trait::async_trait]
impl PhotosServicePort for DefaultPhotosService {
    fn get_config(&self) -> Result<PhotosConfig, String> {
        PhotosService::get_config()
    }

    async fn save_config(&self, config: PhotosConfig) -> Result<(), String> {
        let path = get_photos_config_path();
        config.save_to_file(&path)?;
        self.reset().await;
        reset_photo_library().await;
        Ok(())
    }

    async fn sync(&self) -> Result<PhotoSyncResult, String> {
        let config = self.get_config()?;
        let library = self.get_or_init(&config).await?;
        let source = PathBuf::from(&config.source_folder);
        if !source.exists() {
            return Err(format!(
                "Source photos folder does not exist: {}. On Android, verify DCIM access or camera permissions.",
                config.source_folder
            ));
        }
        library.sync_folder(&source).await
    }

    async fn get_stats(&self) -> Result<LibraryStats, String> {
        let config = self.get_config()?;
        let library = self.get_or_init(&config).await?;
        Ok(library.get_stats().await)
    }

    async fn get_timeline(&self) -> Result<Vec<TimelineGroup>, String> {
        let config = self.get_config()?;
        let library = self.get_or_init(&config).await?;
        Ok(library.get_timeline().await)
    }

    async fn get_albums(&self) -> Result<Vec<Album>, String> {
        let config = self.get_config()?;
        let library = self.get_or_init(&config).await?;
        let cat = library.catalog();
        let cat_lock = cat.read().await;
        Ok(cat_lock.albums.values().cloned().collect())
    }

    async fn create_album(
        &self,
        name: String,
        description: Option<String>,
    ) -> Result<String, String> {
        let config = self.get_config()?;
        let library = self.get_or_init(&config).await?;
        Ok(library.create_album(name, description).await)
    }

    async fn add_to_album(&self, album_id: String, item_ids: Vec<String>) -> Result<bool, String> {
        let config = self.get_config()?;
        let library = self.get_or_init(&config).await?;
        Ok(library.add_to_album(&album_id, &item_ids).await)
    }

    async fn toggle_favorite(&self, item_id: String) -> Result<Option<bool>, String> {
        let config = self.get_config()?;
        let library = self.get_or_init(&config).await?;
        Ok(library.toggle_favorite(&item_id).await)
    }

    async fn search(
        &self,
        query: Option<String>,
        camera: Option<String>,
        favorite_only: bool,
        start_date: Option<String>,
        end_date: Option<String>,
    ) -> Result<Vec<MediaItem>, String> {
        let config = self.get_config()?;
        let library = self.get_or_init(&config).await?;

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
    if let Ok(dir) = std::env::var("CLOUDSYNC_PHOTOS_DIR") {
        PathBuf::from(dir).join("photos_catalog.json")
    } else {
        PathBuf::from("photos_catalog.json")
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::organizer::OrganizeStrategy;
    use crate::PhotosConfig;
    use std::fs;

    #[tokio::test]
    async fn test_photos_service_and_default_implementation() {
        let temp_dir = tempfile::tempdir().unwrap();
        let photos_dir = temp_dir.path().join("photos_src");
        let dest_dir = temp_dir.path().join("photos_dest");
        fs::create_dir_all(&photos_dir).unwrap();
        fs::create_dir_all(&dest_dir).unwrap();

        let cfg_path = temp_dir.path().join("photos_config.toml");
        let cat_path = temp_dir.path().join("photos_catalog.json");

        // Set env vars to isolate the test paths
        std::env::set_var("CLOUDSYNC_PHOTOS_DIR", temp_dir.path());

        let mut config = PhotosConfig {
            source_folder: photos_dir.to_str().unwrap().to_string(),
            destination_folder: "photos_dest".to_string(),
            destination_provider: "local".to_string(),
            strategy: OrganizeStrategy::Flat,
            ..Default::default()
        };
        config
            .provider_settings
            .insert("root".to_string(), dest_dir.to_str().unwrap().to_string());
        config.save_to_file(&cfg_path).unwrap();

        let service = DefaultPhotosService::new();

        // Test config retrieval and save
        let loaded = service.get_config().expect("get_config should succeed");
        assert_eq!(loaded.source_folder, photos_dir.to_str().unwrap());

        service
            .save_config(loaded)
            .await
            .expect("save_config should succeed");

        // Test sync on empty folder
        let sync_res = service.sync().await.expect("sync should succeed");
        assert_eq!(sync_res.files_scanned, 0);

        // Test stats
        let stats = service.get_stats().await.expect("get_stats should succeed");
        assert_eq!(stats.total_items, 0);

        // Test timeline
        let timeline = service
            .get_timeline()
            .await
            .expect("get_timeline should succeed");
        assert!(timeline.is_empty());

        // Test albums operations
        let initial_albums = service
            .get_albums()
            .await
            .expect("get_albums should succeed");
        let initial_count = initial_albums.len();

        let album_id = service
            .create_album("Vacation 2026".into(), Some("Trip".into()))
            .await
            .expect("create_album should succeed");
        assert!(!album_id.is_empty());

        let albums_after = service
            .get_albums()
            .await
            .expect("get_albums should succeed");
        assert_eq!(albums_after.len(), initial_count + 1);
        assert!(albums_after.iter().any(|a| a.name == "Vacation 2026"));

        let added = service
            .add_to_album(album_id.clone(), vec!["non-existent-id".into()])
            .await
            .expect("add_to_album");
        assert!(added); // Album exists so update succeeds even if item ID is pending insertion

        // Test toggle favorite
        let fav = service
            .toggle_favorite("non-existent-id".into())
            .await
            .expect("toggle_favorite");
        assert_eq!(fav, None);

        // Test search
        let results = service
            .search(
                Some("test".into()),
                None,
                false,
                Some("2026-01-01".into()),
                Some("2026-12-31".into()),
            )
            .await
            .expect("search");
        assert!(results.is_empty());

        // Test static PhotosService delegation
        let static_cfg = PhotosService::get_config().expect("PhotosService::get_config");
        assert_eq!(static_cfg.source_folder, photos_dir.to_str().unwrap());
        PhotosService::save_config(static_cfg)
            .await
            .expect("PhotosService::save_config");
        let static_stats = PhotosService::get_stats()
            .await
            .expect("PhotosService::get_stats");
        assert_eq!(static_stats.total_items, 0);
        let static_timeline = PhotosService::get_timeline()
            .await
            .expect("PhotosService::get_timeline");
        assert!(static_timeline.is_empty());
        let static_albums = PhotosService::get_albums()
            .await
            .expect("PhotosService::get_albums");
        let static_initial_count = static_albums.len();
        let static_album_id = PhotosService::create_album("Summer".into(), None)
            .await
            .expect("PhotosService::create_album");
        assert!(!static_album_id.is_empty());
        let static_albums_after = PhotosService::get_albums()
            .await
            .expect("PhotosService::get_albums");
        assert_eq!(static_albums_after.len(), static_initial_count + 1);
        let _ = PhotosService::add_to_album(static_album_id, vec![]).await;
        let _ = PhotosService::toggle_favorite("item1".into()).await;
        let static_search = PhotosService::search(None, None, false, None, None)
            .await
            .expect("PhotosService::search");
        assert!(static_search.is_empty());
        let static_sync = PhotosService::sync().await.expect("PhotosService::sync");
        assert_eq!(static_sync.files_scanned, 0);

        // Test missing source folder error
        let mut invalid_cfg = config.clone();
        invalid_cfg.source_folder = temp_dir
            .path()
            .join("does_not_exist")
            .to_str()
            .unwrap()
            .to_string();
        invalid_cfg.save_to_file(&cfg_path).unwrap();
        service.reset().await;
        reset_photo_library().await;
        let err_sync = service.sync().await;
        assert!(err_sync.is_err());
        let err_static = PhotosService::sync().await;
        assert!(err_static.is_err());

        // Cleanup
        std::env::remove_var("CLOUDSYNC_PHOTOS_DIR");
        let _ = fs::remove_file(cfg_path);
        let _ = fs::remove_file(cat_path);
    }
}
