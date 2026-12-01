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

impl ProviderCredentialsConfig {
    /// Returns all configured credentials paired with their simulation root directory (OCP).
    #[allow(unused_mut, unused_variables)]
    pub fn all_credentials(
        &self,
        roots: &ProviderRootsConfig,
    ) -> Vec<(crate::BackendCredentials, PathBuf)> {
        let mut entries = Vec::new();
        macro_rules! push_cred {
            ($feature:literal, $field:expr, $variant:ident, $root_opt:expr, $default_rel:literal) => {
                #[cfg(feature = $feature)]
                if let Some(c) = &$field {
                    let root = $root_opt
                        .clone()
                        .unwrap_or_else(|| PathBuf::from($default_rel));
                    entries.push((crate::BackendCredentials::$variant(c.clone()), root));
                }
            };
        }

        push_cred!(
            "google_drive",
            self.google_credentials,
            GoogleDrive,
            roots.google_drive_root,
            "./cloud_simulation/google_drive"
        );
        push_cred!(
            "dropbox",
            self.dropbox_credentials,
            Dropbox,
            roots.dropbox_root,
            "./cloud_simulation/dropbox"
        );
        push_cred!(
            "onedrive",
            self.onedrive_credentials,
            OneDrive,
            roots.onedrive_root,
            "./cloud_simulation/onedrive"
        );
        push_cred!(
            "webdav",
            self.webdav_credentials,
            WebDAV,
            roots.webdav_root,
            "./cloud_simulation/webdav"
        );
        push_cred!(
            "s3",
            self.s3_credentials,
            S3,
            roots.s3_root,
            "./cloud_simulation/s3"
        );
        push_cred!(
            "sftp",
            self.sftp_credentials,
            SFTP,
            roots.sftp_root,
            "./cloud_simulation/sftp"
        );
        push_cred!(
            "nextcloud",
            self.nextcloud_credentials,
            Nextcloud,
            roots.nextcloud_root,
            "./cloud_simulation/nextcloud"
        );
        push_cred!(
            "box",
            self.box_credentials,
            Box,
            roots.box_root,
            "./cloud_simulation/box"
        );
        push_cred!(
            "mega",
            self.mega_credentials,
            Mega,
            roots.mega_root,
            "./cloud_simulation/mega"
        );
        push_cred!(
            "azure_blob",
            self.azure_blob_credentials,
            AzureBlob,
            roots.azure_blob_root,
            "./cloud_simulation/azure_blob"
        );
        push_cred!(
            "gcs",
            self.gcs_credentials,
            GCS,
            roots.gcs_root,
            "./cloud_simulation/gcs"
        );
        push_cred!(
            "b2",
            self.b2_credentials,
            B2,
            roots.b2_root,
            "./cloud_simulation/b2"
        );
        push_cred!(
            "pcloud",
            self.pcloud_credentials,
            PCloud,
            roots.pcloud_root,
            "./cloud_simulation/pcloud"
        );
        push_cred!(
            "ipfs",
            self.ipfs_credentials,
            IPFS,
            roots.ipfs_root,
            "./cloud_simulation/ipfs"
        );
        push_cred!(
            "ftp",
            self.ftp_credentials,
            FTP,
            roots.ftp_root,
            "./cloud_simulation/ftp"
        );
        push_cred!(
            "http",
            self.http_credentials,
            HTTP,
            roots.http_root,
            "./cloud_simulation/http"
        );
        push_cred!(
            "smb",
            self.smb_credentials,
            SMB,
            roots.smb_root,
            "./cloud_simulation/smb"
        );

        entries
    }
}
