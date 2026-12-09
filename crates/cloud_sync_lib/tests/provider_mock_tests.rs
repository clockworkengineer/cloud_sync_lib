//! Mock-based integration tests for cloud storage providers to verify REST protocols,
//! API error handling, and specification compliance without external services.

use cloud_sync_core::StorageBackend;
use cloud_sync_lib::*;
use tempfile::tempdir;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn test_http_provider_crud_with_wiremock() {
    let mock_server = MockServer::start().await;

    // 1. Mock List
    let list_json = serde_json::json!([
        {
            "name": "file1.txt",
            "size": 12,
            "is_dir": false
        }
    ]);
    Mock::given(method("GET"))
        .and(path("/"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/json")
                .set_body_json(&list_json),
        )
        .mount(&mock_server)
        .await;

    // 2. Mock Download
    Mock::given(method("GET"))
        .and(path("/file1.txt"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"hello remote"))
        .mount(&mock_server)
        .await;

    // 3. Mock Upload
    Mock::given(method("PUT"))
        .and(path("/file1.txt"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&mock_server)
        .await;

    // 4. Mock Delete
    Mock::given(method("DELETE"))
        .and(path("/file1.txt"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&mock_server)
        .await;

    let creds = HttpCredentials {
        url: mock_server.uri(),
        username: Some("user".into()),
        password: Some("pass".into()),
        bearer_token: None,
        common: CommonProviderSettings::default(),
    };

    let provider = HttpProvider::new(creds);

    // Verify Name
    assert_eq!(provider.name(), "HTTP");

    // Verify List
    let items = provider.list("").await.expect("list items");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].size, 12);

    // Verify Download
    let temp = tempdir().unwrap();
    let dl_file = temp.path().join("downloaded.txt");
    provider
        .download("file1.txt", &dl_file)
        .await
        .expect("download ok");
    assert_eq!(std::fs::read(&dl_file).unwrap(), b"hello remote");

    // Verify Upload
    let ul_file = temp.path().join("local.txt");
    std::fs::write(&ul_file, b"upload content").unwrap();
    provider
        .upload(&ul_file, "file1.txt")
        .await
        .expect("upload ok");

    // Verify Delete
    provider.delete("file1.txt").await.expect("delete ok");
}

#[tokio::test]
async fn test_ipfs_provider_mock() {
    let mock_server = MockServer::start().await;

    // Mock IPFS Add /pinning/pinFileToIPFS
    let add_resp = serde_json::json!({
        "IpfsHash": "QmTest1234567890",
        "PinSize": 42
    });
    Mock::given(method("POST"))
        .and(path("/pinning/pinFileToIPFS"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&add_resp))
        .mount(&mock_server)
        .await;

    // Mock IPFS Cat /ipfs/QmTest
    Mock::given(method("GET"))
        .and(path("/ipfs/QmTest"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"ipfs data"))
        .mount(&mock_server)
        .await;

    // Mock IPFS list /data/pinList
    let ls_resp = serde_json::json!({
        "rows": [
            {
                "ipfs_pin_hash": "QmTest",
                "size": 9,
                "metadata": {
                    "name": "test.txt"
                }
            }
        ]
    });
    Mock::given(method("GET"))
        .and(path("/data/pinList"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&ls_resp))
        .mount(&mock_server)
        .await;

    let creds = IPFSCredentials {
        jwt_token: "jwt_token_123".into(),
        endpoint: Some(mock_server.uri()),
        gateway_url: Some(format!("{}/ipfs/", mock_server.uri())),
        common: CommonProviderSettings::default(),
    };

    let provider = IPFSProvider::new(creds);
    assert_eq!(provider.name(), "IPFS");

    let items = provider.list("").await.expect("list ok");
    assert_eq!(items.len(), 1);

    let temp = tempdir().unwrap();
    let dl_file = temp.path().join("ipfs.txt");
    provider
        .download("QmTest", &dl_file)
        .await
        .expect("download ok");
    assert_eq!(std::fs::read(&dl_file).unwrap(), b"ipfs data");
}

#[tokio::test]
async fn test_b2_provider_mock() {
    let mock_server = MockServer::start().await;

    // Mock authorize account
    let auth_resp = serde_json::json!({
        "accountId": "acc123",
        "authorizationToken": "auth_token_xyz",
        "apiUrl": mock_server.uri(),
        "downloadUrl": mock_server.uri(),
        "allowed": {
            "bucketId": "bkt123",
            "bucketName": "test_bucket",
            "capabilities": ["readFiles", "writeFiles", "deleteFiles", "listFileNames"]
        }
    });
    Mock::given(method("GET"))
        .and(path("/b2api/v2/b2_authorize_account"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&auth_resp))
        .mount(&mock_server)
        .await;

    // Mock list buckets
    let buckets_resp = serde_json::json!({
        "buckets": [
            {
                "bucketId": "bkt123",
                "bucketName": "test_bucket"
            }
        ]
    });
    Mock::given(method("POST"))
        .and(path("/b2api/v2/b2_list_buckets"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&buckets_resp))
        .mount(&mock_server)
        .await;

    // Mock list file names
    let list_resp = serde_json::json!({
        "files": [
            {
                "fileId": "file_123",
                "fileName": "docs/test.txt",
                "contentLength": 15,
                "uploadTimestamp": 1700000000000u64,
                "action": "upload"
            }
        ],
        "nextFileName": null
    });
    Mock::given(method("POST"))
        .and(path("/b2api/v2/b2_list_file_names"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&list_resp))
        .mount(&mock_server)
        .await;

    let creds = B2Credentials {
        bucket: "test_bucket".into(),
        key_id: "kid".into(),
        application_key: "appkey".into(),
        endpoint: Some(mock_server.uri()),
        common: CommonProviderSettings::default(),
    };

    let provider = B2Provider::new(creds);
    assert_eq!(provider.name(), "B2");

    let items = provider.list("").await.expect("b2 list ok");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].size, 15);
}

#[tokio::test]
async fn test_pcloud_provider_mock() {
    let mock_server = MockServer::start().await;

    // Mock listfolder
    let list_resp = serde_json::json!({
        "result": 0,
        "metadata": {
            "contents": [
                {
                    "name": "photo.jpg",
                    "size": 2048,
                    "isfolder": false,
                    "modified": 1700000000u64
                }
            ]
        }
    });
    Mock::given(method("GET"))
        .and(path("/listfolder"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&list_resp))
        .mount(&mock_server)
        .await;

    let creds = PCloudCredentials {
        access_token: "token123".into(),
        endpoint: Some(mock_server.uri()),
        common: CommonProviderSettings::default(),
    };

    let provider = PCloudProvider::new(creds);
    assert_eq!(provider.name(), "pCloud");

    let items = provider.list("").await.expect("pcloud list ok");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].size, 2048);
}

#[tokio::test]
async fn test_azure_blob_provider_mock() {
    let mock_server = MockServer::start().await;

    let xml_response = r#"<?xml version="1.0" encoding="utf-8"?>
<EnumerationResults ServiceEndpoint="http://localhost/">
  <Blobs>
    <Blob>
      <Name>azure_test.pdf</Name>
      <Properties>
        <Content-Length>4096</Content-Length>
      </Properties>
    </Blob>
  </Blobs>
</EnumerationResults>"#;

    Mock::given(method("GET"))
        .and(path("/mycontainer"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/xml")
                .set_body_string(xml_response),
        )
        .mount(&mock_server)
        .await;

    let creds = AzureBlobCredentials {
        account_name: "testaccount".into(),
        account_key: "MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=".into(), // base64 key
        container: "mycontainer".into(),
        endpoint: Some(mock_server.uri()),
        common: CommonProviderSettings::default(),
    };

    let provider = AzureBlobProvider::new(creds);
    assert_eq!(provider.name(), "Azure Blob");

    let items = provider.list("").await.expect("azure list ok");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].size, 4096);
}

#[tokio::test]
async fn test_gcs_provider_mock() {
    let mock_server = MockServer::start().await;

    let gcs_json = serde_json::json!({
        "items": [
            {
                "name": "data/record.csv",
                "size": "512",
                "updated": "2026-11-20T12:00:00Z"
            }
        ]
    });

    Mock::given(method("GET"))
        .and(path("/storage/v1/b/my-gcs-bucket/o"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "application/json")
                .set_body_json(&gcs_json),
        )
        .mount(&mock_server)
        .await;

    let creds = GCSCredentials {
        bucket: "my-gcs-bucket".into(),
        service_account_key_path: String::new(),
        endpoint: Some(mock_server.uri()),
        common: CommonProviderSettings::default(),
    };

    let provider = GCSProvider::new(creds);
    assert_eq!(provider.name(), "GCS");

    let items = provider.list("").await.expect("gcs list ok");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].size, 512);
}

#[tokio::test]
async fn test_box_provider_mock() {
    let mock_server = MockServer::start().await;

    // 1. Mock OAuth token refresh
    let token_resp = serde_json::json!({
        "access_token": "box_test_access_token",
        "expires_in": 3600,
        "token_type": "bearer",
        "refresh_token": "box_new_refresh_token"
    });
    Mock::given(method("POST"))
        .and(path("/oauth2/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&token_resp))
        .mount(&mock_server)
        .await;

    // 2. Mock folder items
    let folder_resp = serde_json::json!({
        "total_count": 1,
        "entries": [
            {
                "id": "file_123",
                "type": "file",
                "name": "box_note.txt",
                "size": 128,
                "content_modified_at": "2026-11-20T12:00:00Z"
            }
        ]
    });
    Mock::given(method("GET"))
        .and(path("/folders/0/items"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&folder_resp))
        .mount(&mock_server)
        .await;

    let creds = OAuthCredentials {
        client_id: "cid".into(),
        client_secret: "csec".into(),
        refresh_token: "rtoken".into(),
        common: CommonProviderSettings::default(),
    };

    let provider = BoxProvider::new(creds).with_endpoints(
        format!("{}/oauth2/token", mock_server.uri()),
        mock_server.uri(),
        mock_server.uri(),
    );
    assert_eq!(provider.name(), "Box");

    let items = provider.list("").await.expect("box list ok");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].size, 128);
}
