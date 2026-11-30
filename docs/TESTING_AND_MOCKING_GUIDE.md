# Cloud Sync Testing and Mocking Guide

**Scope:** Complete guide for writing, running, and analyzing tests across the Cloud Sync workspace.  
**Version:** 0.4.0  

---

## 1. Testing Architecture Overview

Cloud Sync employs a multi-tiered testing strategy designed to verify domain logic, network protocol correctness, and UI responsiveness without relying on live cloud credentials.

```mermaid
graph TD
    subgraph L1["Layer 1: Pure Unit Tests"]
        U1["State calculations & Path validation"]
        U2["Planner decision matrices (SyncPlanner)"]
        U3["Checksum & Ignore pattern parsers"]
    end

    subgraph L2["Layer 2: Contract Compliance Testing"]
        C1["verify_backend_compliance()"]
        C2["Standardized specification conformance across providers"]
    end

    subgraph L3["Layer 3: Offline Protocol Mocking (Wiremock)"]
        M1["HTTP REST / autoindex mocking"]
        M2["Cloud provider JSON/XML API mocking (B2, GCS, Azure, Box, IPFS, pCloud)"]
    end

    subgraph L4["Layer 4: In-Process UI & IPC Testing"]
        I1["Axum route handlers direct execution"]
        I2["Tauri command handlers with MockDaemonClient"]
    end

    L1 --> L2 --> L3 --> L4
```

---

## 2. Running Workspace Tests

### Full Test Suite
To run all unit tests, integration tests, and doc-tests across all 9 crates with all features enabled:

```powershell
# Windows PowerShell
cargo test --workspace --all-features

# Linux / macOS
cargo test --workspace --all-features
```

### Running Specific Crate Tests
```powershell
# Core domain tests
cargo test -p cloud_sync_core

# Daemon planning, versioning, and conflict tests
cargo test -p cloud_sync_daemon

# Photos Hub service and CLI tests
cargo test -p cloud_sync_photos

# UI route handlers
cargo test -p cloud_sync_ui
```

---

## 3. Offline Cloud Provider Mocking with `wiremock`

Integration tests for cloud storage providers are located in [`crates/cloud_sync_lib/tests/provider_mock_tests.rs`](file:///C:/Projects/cloud_sync_lib/crates/cloud_sync_lib/tests/provider_mock_tests.rs). These tests simulate cloud provider REST endpoints locally without external network requests or paid accounts.

### 3.1. Standard Wiremock Recipe
1. **Start Mock Server**:
   ```rust
   let mock_server = MockServer::start().await;
   ```
2. **Mount Mock Expectations**:
   ```rust
   use wiremock::matchers::{method, path};
   use wiremock::{Mock, ResponseTemplate};

   Mock::given(method("GET"))
       .and(path("/api/endpoint"))
       .respond_with(ResponseTemplate::new(200).set_body_json(&json_payload))
       .mount(&mock_server)
       .await;
   ```
3. **Instantiate Provider with Mock Endpoint**:
   Point `endpoint` or custom URLs to `mock_server.uri()`.
4. **Assert Provider Operations**:
   Invoke `list`, `upload`, `download`, or `delete` and assert the result.

---

### 3.2. Provider Mocking Examples

#### Google Cloud Storage (GCS)
```rust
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
        .and(path("/storage/v1/b/my-bucket/o"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&gcs_json))
        .mount(&mock_server)
        .await;

    let creds = GCSCredentials {
        bucket: "my-bucket".into(),
        service_account_key_path: String::new(),
        endpoint: Some(mock_server.uri()),
        common: CommonProviderSettings::default(),
    };

    let provider = GCSProvider::new(creds);
    let items = provider.list("").await.unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].size, 512);
}
```

#### Azure Blob Storage (XML Autoindex)
```rust
#[tokio::test]
async fn test_azure_blob_provider_mock() {
    let mock_server = MockServer::start().await;

    let xml_response = r#"<?xml version="1.0" encoding="utf-8"?>
<EnumerationResults ServiceEndpoint="http://localhost/">
  <Blobs>
    <Blob>
      <Name>doc.pdf</Name>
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
        account_key: "MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=".into(),
        container: "mycontainer".into(),
        endpoint: Some(mock_server.uri()),
        common: CommonProviderSettings::default(),
    };

    let provider = AzureBlobProvider::new(creds);
    let items = provider.list("").await.unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].size, 4096);
}
```

---

## 4. Measuring Code Coverage with `cargo llvm-cov`

The workspace is instrumented with LLVM source-based code coverage.

### 4.1. Prerequisites
Install `cargo-llvm-cov`:
```powershell
cargo install cargo-llvm-cov
```

### 4.2. Running Coverage

#### Summary Mode (Terminal Report)
```powershell
cargo llvm-cov --workspace --summary-only
```

#### Detailed HTML Visual Report
Generates an interactive HTML coverage viewer with line-by-line highlighting:
```powershell
cargo llvm-cov --workspace --html --output-dir target/llvm-cov/html
```
Open `target/llvm-cov/html/index.html` in your browser.

#### Generating LCOV for CI Integration
```powershell
cargo llvm-cov --workspace --lcov --output-path lcov.info
```

---

## 5. Testing Best Practices & Checklist

1. **Deterministic Tests**: Tests must never rely on remote servers or network connectivity. Use `wiremock` or `MockStorageBackend`.
2. **File Isolation**: Always use `tempfile::tempdir()` for local temporary files. Never write hardcoded paths to the working directory.
3. **Multi-Platform Support**: Use `PathBuf` and forward slashes or `join()` rather than raw backslash string literals (`\`).
4. **Error Coverage**: Test both happy paths and error translations (`401 Unauthorized`, `404 Not Found`, invalid tokens).
5. **No Warnings**: All tests must compile cleanly with `0 warnings` under `-D warnings`.
