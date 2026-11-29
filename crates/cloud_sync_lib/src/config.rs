//! Shared provider configuration structs and models.

use crate::{
    AzureBlobCredentials, B2Credentials, FtpCredentials, GCSCredentials, HttpCredentials,
    IPFSCredentials, MegaCredentials, NextcloudCredentials, OAuthCredentials, PCloudCredentials,
    S3Credentials, SFTPCredentials, SmbCredentials, WebDAVCredentials,
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Shared configuration holding root directories for all supported storage backends.
#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct ProviderRootsConfig {
    pub watch_directory: Option<PathBuf>,
    pub google_drive_root: Option<PathBuf>,
    pub dropbox_root: Option<PathBuf>,
    pub onedrive_root: Option<PathBuf>,
    pub webdav_root: Option<PathBuf>,
    pub s3_root: Option<PathBuf>,
    pub sftp_root: Option<PathBuf>,
    pub nextcloud_root: Option<PathBuf>,
    pub box_root: Option<PathBuf>,
    pub mega_root: Option<PathBuf>,
    pub azure_blob_root: Option<PathBuf>,
    pub gcs_root: Option<PathBuf>,
    pub b2_root: Option<PathBuf>,
    pub pcloud_root: Option<PathBuf>,
    pub ipfs_root: Option<PathBuf>,
    pub ftp_root: Option<PathBuf>,
    pub http_root: Option<PathBuf>,
    pub smb_root: Option<PathBuf>,
}

impl ProviderRootsConfig {
    /// Expands any tildes (`~`) in all configured root paths in-place.
    pub fn expand_paths(&mut self) {
        let expand = |opt: &mut Option<PathBuf>| {
            if let Some(p) = opt.take() {
                *opt = Some(crate::paths::expand_path(p));
            }
        };
        expand(&mut self.watch_directory);
        expand(&mut self.google_drive_root);
        expand(&mut self.dropbox_root);
        expand(&mut self.onedrive_root);
        expand(&mut self.webdav_root);
        expand(&mut self.s3_root);
        expand(&mut self.sftp_root);
        expand(&mut self.nextcloud_root);
        expand(&mut self.box_root);
        expand(&mut self.mega_root);
        expand(&mut self.azure_blob_root);
        expand(&mut self.gcs_root);
        expand(&mut self.b2_root);
        expand(&mut self.pcloud_root);
        expand(&mut self.ipfs_root);
        expand(&mut self.ftp_root);
        expand(&mut self.http_root);
        expand(&mut self.smb_root);
    }
}

/// Shared configuration holding credentials for all supported storage backends.
#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct ProviderCredentialsConfig {
    pub google_credentials: Option<OAuthCredentials>,
    pub dropbox_credentials: Option<OAuthCredentials>,
    pub onedrive_credentials: Option<OAuthCredentials>,
    pub webdav_credentials: Option<WebDAVCredentials>,
    pub s3_credentials: Option<S3Credentials>,
    pub sftp_credentials: Option<SFTPCredentials>,
    pub nextcloud_credentials: Option<NextcloudCredentials>,
    pub box_credentials: Option<OAuthCredentials>,
    pub mega_credentials: Option<MegaCredentials>,
    pub azure_blob_credentials: Option<AzureBlobCredentials>,
    pub gcs_credentials: Option<GCSCredentials>,
    pub b2_credentials: Option<B2Credentials>,
    pub pcloud_credentials: Option<PCloudCredentials>,
    pub ipfs_credentials: Option<IPFSCredentials>,
    pub ftp_credentials: Option<FtpCredentials>,
    pub http_credentials: Option<HttpCredentials>,
    pub smb_credentials: Option<SmbCredentials>,
}
