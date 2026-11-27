//! MEGA storage backend provider implementation.
//!
//! Handles interaction with the MEGA.nz API using client-side encryption.

use crate::providers::MegaCredentials;
use crate::traits::{StorageBackend, StorageError, StorageItem};
use async_trait::async_trait;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use tokio::fs::File;
use tokio_util::compat::{TokioAsyncReadCompatExt, TokioAsyncWriteCompatExt};

/// Storage provider client for MEGA.nz.
pub struct MegaProvider {
    credentials: MegaCredentials,
    timeout: Option<std::time::Duration>,
    custom_headers: Option<reqwest::header::HeaderMap>,
}

crate::impl_provider_builder!(MegaProvider, MegaProviderBuilder, MegaCredentials);

/// Helper to map `mega::Error` into semantic `StorageError` variants specifically for login.
pub(crate) fn map_mega_login_error(err: mega::Error) -> StorageError {
    match err {
        mega::Error::MegaError(mega::ErrorCode::ENOENT) => StorageError::Authentication(
            "MEGA login failed: Invalid email or password (user not found on MEGA)".to_string(),
        ),
        other => map_mega_error(other),
    }
}

/// Helper to map `mega::Error` into semantic `StorageError` variants.
pub(crate) fn map_mega_error(err: mega::Error) -> StorageError {
    match err {
        mega::Error::MegaError(mega::ErrorCode::EBLOCKED) => StorageError::Authentication(
            "MEGA account is administratively blocked, suspended, or requires verification at https://mega.nz".to_string(),
        ),
        mega::Error::MegaError(mega::ErrorCode::ESID) => StorageError::AuthenticationExpired(
            "MEGA session expired or invalid".to_string(),
        ),
        mega::Error::MegaError(mega::ErrorCode::EACCESS) => StorageError::Authentication(
            "MEGA access denied".to_string(),
        ),
        mega::Error::MegaError(mega::ErrorCode::EMFAREQUIRED) => StorageError::Authentication(
            "MEGA multi-factor authentication required".to_string(),
        ),
        mega::Error::MegaError(mega::ErrorCode::ENOENT) => StorageError::NotFound(
            "MEGA remote path not found".to_string(),
        ),
        mega::Error::MegaError(mega::ErrorCode::EEXIST) => StorageError::Conflict(
            "MEGA item already exists".to_string(),
        ),
        mega::Error::MegaError(
            mega::ErrorCode::ERATELIMIT
            | mega::ErrorCode::ETOOMANY
            | mega::ErrorCode::ETOOMANYCONNECTIONS,
        ) => StorageError::RateLimit {
            message: "MEGA rate limit exceeded".to_string(),
            retry_after: None,
        },
        mega::Error::MegaError(
            mega::ErrorCode::EOVERQUOTA
            | mega::ErrorCode::EGOINGOVERQUOTA
            | mega::ErrorCode::EPAYWALL,
        ) => StorageError::Provider {
            message: "MEGA storage quota exceeded".to_string(),
            status: Some(507),
        },
        mega::Error::IoError(e) => StorageError::Io(e),
        other => StorageError::Provider {
            message: other.to_string(),
            status: None,
        },
    }
}

impl MegaProvider {
    /// Creates a new `MegaProvider` with custom HTTP client options.
    pub fn with_client_options(
        credentials: MegaCredentials,
        timeout: Option<std::time::Duration>,
        custom_headers: Option<reqwest::header::HeaderMap>,
    ) -> Self {
        Self {
            credentials,
            timeout,
            custom_headers,
        }
    }

    /// Helper to resolve a path to a MEGA Node by traversing the account hierarchy.
    ///
    /// If `create_folders` is true, missing intermediate folders will be created.
    async fn resolve_node(
        client: &mega::Client,
        path_str: &str,
        destination_folder: Option<&str>,
        create_folders: bool,
    ) -> Result<mega::Node, StorageError> {
        let mut nodes = client.fetch_own_nodes().await.map_err(map_mega_error)?;

        // Find the root node
        let mut current_node = nodes
            .iter()
            .find(|n| n.kind() == mega::NodeKind::Root)
            .cloned()
            .ok_or_else(|| StorageError::NotFound("MEGA root folder not found".to_string()))?;

        let normalized_dest_opt =
            destination_folder.map(|dest| super::utils::normalize_remote_path(dest));
        let normalized_path = super::utils::normalize_remote_path(path_str);
        let mut segments = Vec::new();

        if let Some(ref dest) = normalized_dest_opt {
            let clean_dest = dest.trim_matches('/');
            if !clean_dest.is_empty() {
                for seg in clean_dest.split('/') {
                    segments.push(seg);
                }
            }
        }

        let clean_path = normalized_path.trim_start_matches('/');
        if !clean_path.is_empty() {
            for seg in clean_path.split('/') {
                segments.push(seg);
            }
        }

        if segments.is_empty() {
            return Ok(current_node);
        }

        for segment in segments.iter() {
            // Find child node matching the segment name
            let child = current_node
                .children()
                .iter()
                .filter_map(|child_hash| nodes.iter().find(|n| n.hash() == child_hash))
                .find(|n| n.name() == *segment)
                .cloned();

            match child {
                Some(node) => {
                    current_node = node;
                }
                None => {
                    if create_folders {
                        // Create folder
                        client
                            .create_dir(&current_node, segment)
                            .await
                            .map_err(map_mega_error)?;

                        // Re-fetch nodes to get the new folder's hash/node
                        let updated_nodes =
                            client.fetch_own_nodes().await.map_err(map_mega_error)?;

                        current_node = updated_nodes
                            .iter()
                            .filter_map(|n| {
                                if n.parent() == Some(current_node.hash()) && n.name() == *segment {
                                    Some(n.clone())
                                } else {
                                    None
                                }
                            })
                            .next()
                            .ok_or_else(|| StorageError::Provider {
                                message: "Failed to retrieve created folder".to_string(),
                                status: None,
                            })?;
                        nodes = updated_nodes;
                    } else {
                        return Err(StorageError::NotFound(format!(
                            "Path segment '{}' not found",
                            segment
                        )));
                    }
                }
            }
        }

        Ok(current_node)
    }
}

#[async_trait]
impl StorageBackend for MegaProvider {
    fn name(&self) -> &str {
        "MEGA"
    }

    async fn upload(&self, local_path: &Path, remote_path: &str) -> Result<(), StorageError> {
        let email = self.credentials.email.clone();
        let password = self.credentials.password.clone();
        let dest_folder = self.credentials.common.destination_folder.clone();
        let local_path = local_path.to_path_buf();
        let remote_path = remote_path.to_string();

        let timeout = self.timeout;
        let custom_headers = self.custom_headers.clone();

        tokio::task::spawn_blocking(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| StorageError::Provider {
                    message: e.to_string(),
                    status: None,
                })?;

            rt.block_on(async {
                let mut client = mega::Client::builder()
                    .build(super::utils::build_http_client(timeout, custom_headers))
                    .map_err(|e| StorageError::Provider {
                        message: e.to_string(),
                        status: None,
                    })?;

                client
                    .login(&email, &password, None)
                    .await
                    .map_err(map_mega_login_error)?;

                // Determine destination folder and file name
                let path = Path::new(&remote_path);
                let file_name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .ok_or_else(|| StorageError::Provider {
                        message: "Invalid remote file name".to_string(),
                        status: None,
                    })?
                    .to_string();

                let parent_path = path.parent().and_then(|p| p.to_str()).unwrap_or("");

                // Resolve parent directory (incorporating destination_folder prefix)
                let parent_node =
                    Self::resolve_node(&client, parent_path, dest_folder.as_deref(), true).await?;

                // If file already exists, delete it first to prevent duplicates
                let nodes = client.fetch_own_nodes().await.map_err(map_mega_error)?;

                let existing = parent_node
                    .children()
                    .iter()
                    .filter_map(|h| nodes.iter().find(|n| n.hash() == h))
                    .find(|n| n.name() == file_name);

                if let Some(node) = existing {
                    client.delete_node(node).await.map_err(map_mega_error)?;
                }

                // Upload file (wrapping tokio::fs::File into compat futures_io::AsyncRead)
                let file = File::open(&local_path).await?;
                let metadata = file.metadata().await?;
                let size = metadata.len();
                let compat_file = file.compat();

                client
                    .upload_node(&parent_node, &file_name, size, compat_file)
                    .await
                    .map_err(map_mega_error)?;

                Ok(())
            })
        })
        .await
        .map_err(|e| StorageError::Provider {
            message: e.to_string(),
            status: None,
        })?
    }

    async fn download(&self, remote_path: &str, local_path: &Path) -> Result<(), StorageError> {
        let email = self.credentials.email.clone();
        let password = self.credentials.password.clone();
        let dest_folder = self.credentials.common.destination_folder.clone();
        let local_path = local_path.to_path_buf();
        let remote_path = remote_path.to_string();

        let timeout = self.timeout;
        let custom_headers = self.custom_headers.clone();

        tokio::task::spawn_blocking(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| StorageError::Provider {
                    message: e.to_string(),
                    status: None,
                })?;

            rt.block_on(async {
                let mut client = mega::Client::builder()
                    .build(super::utils::build_http_client(timeout, custom_headers))
                    .map_err(|e| StorageError::Provider {
                        message: e.to_string(),
                        status: None,
                    })?;

                client
                    .login(&email, &password, None)
                    .await
                    .map_err(map_mega_login_error)?;

                let node = Self::resolve_node(&client, &remote_path, dest_folder.as_deref(), false)
                    .await?;
                if node.kind() != mega::NodeKind::File {
                    return Err(StorageError::Provider {
                        message: "Cannot download a directory".to_string(),
                        status: None,
                    });
                }

                // Wrap tokio::fs::File into compat futures_io::AsyncWrite
                let file = File::create(&local_path).await?;
                let compat_file = file.compat_write();
                client
                    .download_node(&node, compat_file)
                    .await
                    .map_err(map_mega_error)?;

                Ok(())
            })
        })
        .await
        .map_err(|e| StorageError::Provider {
            message: e.to_string(),
            status: None,
        })?
    }

    async fn delete(&self, remote_path: &str) -> Result<(), StorageError> {
        let email = self.credentials.email.clone();
        let password = self.credentials.password.clone();
        let dest_folder = self.credentials.common.destination_folder.clone();
        let remote_path = remote_path.to_string();

        let timeout = self.timeout;
        let custom_headers = self.custom_headers.clone();

        tokio::task::spawn_blocking(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| StorageError::Provider {
                    message: e.to_string(),
                    status: None,
                })?;

            rt.block_on(async {
                let mut client = mega::Client::builder()
                    .build(super::utils::build_http_client(timeout, custom_headers))
                    .map_err(|e| StorageError::Provider {
                        message: e.to_string(),
                        status: None,
                    })?;

                client
                    .login(&email, &password, None)
                    .await
                    .map_err(map_mega_login_error)?;

                let node = Self::resolve_node(&client, &remote_path, dest_folder.as_deref(), false)
                    .await?;
                client.delete_node(&node).await.map_err(map_mega_error)?;
                Ok(())
            })
        })
        .await
        .map_err(|e| StorageError::Provider {
            message: e.to_string(),
            status: None,
        })?
    }

    async fn list(&self, remote_path: &str) -> Result<Vec<StorageItem>, StorageError> {
        let email = self.credentials.email.clone();
        let password = self.credentials.password.clone();
        let dest_folder = self.credentials.common.destination_folder.clone();
        let remote_path = remote_path.to_string();

        let timeout = self.timeout;
        let custom_headers = self.custom_headers.clone();

        tokio::task::spawn_blocking(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| StorageError::Provider {
                    message: e.to_string(),
                    status: None,
                })?;

            rt.block_on(async {
                let mut client = mega::Client::builder()
                    .build(super::utils::build_http_client(timeout, custom_headers))
                    .map_err(|e| StorageError::Provider {
                        message: e.to_string(),
                        status: None,
                    })?;

                client
                    .login(&email, &password, None)
                    .await
                    .map_err(map_mega_login_error)?;

                let folder_node = match Self::resolve_node(
                    &client,
                    &remote_path,
                    dest_folder.as_deref(),
                    false,
                )
                .await
                {
                    Ok(node) => node,
                    Err(StorageError::NotFound(_)) if remote_path.is_empty() => {
                        // If the root destination folder does not exist yet on MEGA, treat as empty directory
                        return Ok(Vec::new());
                    }
                    Err(e) => return Err(e),
                };

                let nodes = client.fetch_own_nodes().await.map_err(map_mega_error)?;

                let items = folder_node
                    .children()
                    .iter()
                    .filter_map(|hash| nodes.iter().find(|n| n.hash() == hash))
                    .map(|n| {
                        let is_dir = n.kind() == mega::NodeKind::Folder;
                        let relative_path = if remote_path.is_empty() {
                            PathBuf::from(n.name())
                        } else {
                            Path::new(&remote_path).join(n.name())
                        };

                        StorageItem {
                            path: relative_path,
                            size: n.size(),
                            modified: n
                                .created_at()
                                .map(|dt| SystemTime::from(*dt))
                                .unwrap_or_else(SystemTime::now),
                            is_dir,
                            checksum: None,
                            permissions: None,
                        }
                    })
                    .collect();

                Ok(items)
            })
        })
        .await
        .map_err(|e| StorageError::Provider {
            message: e.to_string(),
            status: None,
        })?
    }
}

/// Builder for [`MegaProvider`].
pub struct MegaProviderBuilder {
    pub credentials: MegaCredentials,
    pub timeout: Option<std::time::Duration>,
    pub custom_headers: Option<reqwest::header::HeaderMap>,
}

impl MegaProviderBuilder {
    /// Creates a new builder with the required credentials.
    pub fn new(credentials: MegaCredentials) -> Self {
        Self {
            credentials,
            timeout: None,
            custom_headers: None,
        }
    }

    /// Builds the provider.
    pub fn build(self) -> MegaProvider {
        MegaProvider::with_client_options(self.credentials, self.timeout, self.custom_headers)
    }
}
