use cloud_sync_core::{StorageBackend, StorageError};
use serde_json::Value as JsonValue;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock, RwLock};

#[allow(dead_code)]
fn config_err(e: impl std::fmt::Display) -> StorageError {
    StorageError::Provider {
        message: format!("Configuration error: {}", e),
        status: None,
    }
}

/// Pluggable factory trait for instantiating storage backends (Open/Closed Principle).
pub trait BackendFactory: Send + Sync {
    /// Returns the unique string identifier for the provider (e.g., "google_drive", "s3", "local").
    fn provider_name(&self) -> &'static str;

    /// Instantiates a thread-safe `StorageBackend` reference from JSON configuration parameters.
    fn create(
        &self,
        config: &JsonValue,
        sim_root: PathBuf,
    ) -> Result<Arc<dyn StorageBackend>, StorageError>;
}

/// Thread-safe dynamic registry allowing self-registration of storage backend factories.
pub struct DynamicBackendRegistry {
    factories: RwLock<HashMap<&'static str, Box<dyn BackendFactory>>>,
}

impl DynamicBackendRegistry {
    pub fn new() -> Self {
        Self {
            factories: RwLock::new(HashMap::new()),
        }
    }

    /// Registers a new provider factory into the dynamic registry without modifying central core files.
    pub fn register(&self, factory: Box<dyn BackendFactory>) {
        if let Ok(mut lock) = self.factories.write() {
            lock.insert(factory.provider_name(), factory);
        }
    }

    /// Looks up and instantiates a backend dynamically by provider name from JSON.
    pub fn create_backend(
        &self,
        provider_name: &str,
        config: &JsonValue,
        sim_root: PathBuf,
    ) -> Result<Arc<dyn StorageBackend>, StorageError> {
        if let Ok(lock) = self.factories.read() {
            if let Some(factory) = lock.get(provider_name) {
                return factory.create(config, sim_root);
            }
        }
        Err(StorageError::NotFound(format!(
            "Provider factory '{}' not registered in DynamicBackendRegistry",
            provider_name
        )))
    }

    /// Returns a new registry pre-populated with standard provider factories based on compiled features.
    pub fn with_defaults() -> Self {
        let registry = Self::new();
        registry.register(Box::new(LocalSimFactory));

        #[cfg(feature = "google_drive")]
        registry.register(Box::new(GoogleDriveFactory));
        #[cfg(feature = "dropbox")]
        registry.register(Box::new(DropboxFactory));
        #[cfg(feature = "onedrive")]
        registry.register(Box::new(OneDriveFactory));
        #[cfg(feature = "webdav")]
        registry.register(Box::new(WebDAVFactory));
        #[cfg(feature = "s3")]
        registry.register(Box::new(S3Factory));
        #[cfg(feature = "box")]
        registry.register(Box::new(BoxFactory));
        #[cfg(feature = "nextcloud")]
        registry.register(Box::new(NextcloudFactory));
        #[cfg(feature = "mega")]
        registry.register(Box::new(MegaFactory));
        #[cfg(feature = "sftp")]
        registry.register(Box::new(SFTPFactory));
        #[cfg(feature = "azure_blob")]
        registry.register(Box::new(AzureBlobFactory));
        #[cfg(feature = "b2")]
        registry.register(Box::new(B2Factory));
        #[cfg(feature = "pcloud")]
        registry.register(Box::new(PCloudFactory));
        #[cfg(feature = "gcs")]
        registry.register(Box::new(GCSFactory));
        #[cfg(feature = "ipfs")]
        registry.register(Box::new(IPFSFactory));
        #[cfg(feature = "ftp")]
        registry.register(Box::new(FtpFactory));
        #[cfg(feature = "http")]
        registry.register(Box::new(HttpFactory));
        #[cfg(feature = "smb")]
        registry.register(Box::new(SmbFactory));

        registry
    }

    /// Returns a shared reference to the global singleton dynamic registry.
    pub fn global() -> &'static DynamicBackendRegistry {
        static INSTANCE: OnceLock<DynamicBackendRegistry> = OnceLock::new();
        INSTANCE.get_or_init(DynamicBackendRegistry::with_defaults)
    }
}

impl Default for DynamicBackendRegistry {
    fn default() -> Self {
        Self::with_defaults()
    }
}

// ---------------- Built-in Provider Factories ----------------

pub struct LocalSimFactory;

impl BackendFactory for LocalSimFactory {
    fn provider_name(&self) -> &'static str {
        "local"
    }

    fn create(
        &self,
        _config: &JsonValue,
        sim_root: PathBuf,
    ) -> Result<Arc<dyn StorageBackend>, StorageError> {
        Ok(Arc::new(super::local_sim::LocalSimulation::new(
            sim_root,
            "local".to_string(),
        )))
    }
}

macro_rules! define_backend_factory {
    ($struct_name:ident, $feature:literal, $provider_name:literal, $creds_type:ty, $variant:ident) => {
        #[cfg(feature = $feature)]
        pub struct $struct_name;

        #[cfg(feature = $feature)]
        impl BackendFactory for $struct_name {
            fn provider_name(&self) -> &'static str {
                $provider_name
            }

            fn create(
                &self,
                config: &JsonValue,
                sim_root: PathBuf,
            ) -> Result<Arc<dyn StorageBackend>, StorageError> {
                let creds: $creds_type =
                    serde_json::from_value(config.clone()).map_err(config_err)?;
                Ok(super::BackendRegistry::create_backend(
                    super::BackendCredentials::$variant(creds),
                    sim_root,
                ))
            }
        }
    };
}

define_backend_factory!(
    GoogleDriveFactory,
    "google_drive",
    "google_drive",
    super::OAuthCredentials,
    GoogleDrive
);
define_backend_factory!(
    DropboxFactory,
    "dropbox",
    "dropbox",
    super::OAuthCredentials,
    Dropbox
);
define_backend_factory!(
    OneDriveFactory,
    "onedrive",
    "onedrive",
    super::OAuthCredentials,
    OneDrive
);
define_backend_factory!(
    WebDAVFactory,
    "webdav",
    "webdav",
    super::WebDAVCredentials,
    WebDAV
);
define_backend_factory!(S3Factory, "s3", "s3", super::S3Credentials, S3);
define_backend_factory!(BoxFactory, "box", "box", super::OAuthCredentials, Box);
define_backend_factory!(
    NextcloudFactory,
    "nextcloud",
    "nextcloud",
    super::NextcloudCredentials,
    Nextcloud
);
define_backend_factory!(MegaFactory, "mega", "mega", super::MegaCredentials, Mega);
define_backend_factory!(SFTPFactory, "sftp", "sftp", super::SFTPCredentials, SFTP);
define_backend_factory!(
    AzureBlobFactory,
    "azure_blob",
    "azure_blob",
    super::AzureBlobCredentials,
    AzureBlob
);
define_backend_factory!(B2Factory, "b2", "b2", super::B2Credentials, B2);
define_backend_factory!(
    PCloudFactory,
    "pcloud",
    "pcloud",
    super::PCloudCredentials,
    PCloud
);
define_backend_factory!(GCSFactory, "gcs", "gcs", super::GCSCredentials, GCS);
define_backend_factory!(IPFSFactory, "ipfs", "ipfs", super::IPFSCredentials, IPFS);
define_backend_factory!(FtpFactory, "ftp", "ftp", super::FtpCredentials, FTP);
define_backend_factory!(HttpFactory, "http", "http", super::HttpCredentials, HTTP);
define_backend_factory!(SmbFactory, "smb", "smb", super::SmbCredentials, SMB);

#[cfg(test)]
mod tests {
    use super::*;

    struct CustomTestFactory;

    impl BackendFactory for CustomTestFactory {
        fn provider_name(&self) -> &'static str {
            "custom_mock"
        }

        fn create(
            &self,
            _config: &JsonValue,
            sim_root: PathBuf,
        ) -> Result<Arc<dyn StorageBackend>, StorageError> {
            Ok(Arc::new(super::super::local_sim::LocalSimulation::new(
                sim_root,
                "custom_mock".to_string(),
            )))
        }
    }

    #[test]
    fn test_dynamic_registry_registration_and_build() {
        let registry = DynamicBackendRegistry::new();
        registry.register(Box::new(CustomTestFactory));

        let res = registry.create_backend(
            "custom_mock",
            &serde_json::json!({}),
            PathBuf::from("dummy_dir"),
        );
        assert!(res.is_ok());
        let backend = res.unwrap();
        assert_eq!(backend.name(), "custom_mock");

        let unknown = registry.create_backend(
            "nonexistent",
            &serde_json::json!({}),
            PathBuf::from("dummy_dir"),
        );
        assert!(unknown.is_err());
    }

    #[test]
    fn test_dynamic_registry_default_providers() {
        let registry = DynamicBackendRegistry::with_defaults();
        let res =
            registry.create_backend("local", &serde_json::json!({}), PathBuf::from("sim_dir"));
        assert!(res.is_ok());

        assert_eq!(
            registry
                .create_backend("local", &serde_json::json!({}), PathBuf::from("sim_dir"))
                .unwrap()
                .name(),
            "local"
        );

        // Test singleton accessor
        let global_reg = DynamicBackendRegistry::global();
        assert!(global_reg
            .create_backend("local", &serde_json::json!({}), PathBuf::from("sim_dir"))
            .is_ok());

        // Test invalid configuration for local or unregistered
        let bad = registry.create_backend(
            "unknown_provider_xyz",
            &serde_json::json!({}),
            PathBuf::from("sim_dir"),
        );
        assert!(bad.is_err());

        // Test each factory's provider instantiation through dynamic registry when compiled
        #[cfg(feature = "google_drive")]
        assert!(registry.create_backend("google_drive", &serde_json::json!({ "client_id": "cid", "client_secret": "csec", "refresh_token": "tok" }), PathBuf::from("sim_dir")).is_ok());

        #[cfg(feature = "dropbox")]
        assert!(registry.create_backend("dropbox", &serde_json::json!({ "client_id": "cid", "client_secret": "csec", "refresh_token": "tok" }), PathBuf::from("sim_dir")).is_ok());

        #[cfg(feature = "onedrive")]
        assert!(registry.create_backend("onedrive", &serde_json::json!({ "client_id": "cid", "client_secret": "csec", "refresh_token": "tok" }), PathBuf::from("sim_dir")).is_ok());

        #[cfg(feature = "box")]
        assert!(registry.create_backend("box", &serde_json::json!({ "client_id": "cid", "client_secret": "csec", "refresh_token": "tok" }), PathBuf::from("sim_dir")).is_ok());

        #[cfg(feature = "webdav")]
        assert!(registry.create_backend("webdav", &serde_json::json!({ "url": "http://localhost:8080", "username": "user", "password": "pwd" }), PathBuf::from("sim_dir")).is_ok());

        #[cfg(feature = "s3")]
        {
            assert!(registry.create_backend("s3", &serde_json::json!({ "bucket": "my-bucket", "region": "us-east-1", "access_key_id": "key", "secret_access_key": "sec" }), PathBuf::from("sim_dir")).is_ok());
            let bad_s3 = registry.create_backend(
                "s3",
                &serde_json::json!({ "bucket": 123 }),
                PathBuf::from("sim_dir"),
            );
            assert!(bad_s3.is_err());
        }

        #[cfg(feature = "nextcloud")]
        assert!(registry.create_backend("nextcloud", &serde_json::json!({ "url": "http://localhost:8080", "username": "user", "app_password": "pwd" }), PathBuf::from("sim_dir")).is_ok());

        #[cfg(feature = "mega")]
        assert!(registry
            .create_backend(
                "mega",
                &serde_json::json!({ "email": "user@example.com", "password": "pwd" }),
                PathBuf::from("sim_dir")
            )
            .is_ok());

        #[cfg(feature = "ftp")]
        assert!(registry
            .create_backend(
                "ftp",
                &serde_json::json!({ "host": "localhost", "username": "user" }),
                PathBuf::from("sim_dir")
            )
            .is_ok());

        #[cfg(feature = "http")]
        assert!(registry
            .create_backend(
                "http",
                &serde_json::json!({ "url": "http://localhost:8080" }),
                PathBuf::from("sim_dir")
            )
            .is_ok());

        #[cfg(feature = "smb")]
        assert!(registry
            .create_backend(
                "smb",
                &serde_json::json!({ "server": "localhost", "share": "data" }),
                PathBuf::from("sim_dir")
            )
            .is_ok());
    }
}
