# SOLID and DRY Architecture in Cloud Sync

**Version:** 0.4.0  
**Scope:** Architectural reference & design pattern guide across all 9 workspace crates.  

---

## 1. Overview & Architectural Goals

The Cloud Sync workspace was refactored under strict adherence to **SOLID design principles** and **DRY (Don't Repeat Yourself)** software engineering practices. In systems programming with Rust, applying these principles provides:

1. **High Testability**: Decoupling I/O and OS dependencies allows isolated unit testing and socket-free integration tests without live cloud accounts.
2. **Modularity & Extensibility**: Adding a new cloud provider, organization strategy, or conflict policy requires zero modifications to existing core engines.
3. **Resilience & Reliability**: Single-purpose components isolate failures (e.g. metadata extraction failures do not corrupt catalog transactions).

---

## 2. SOLID Principles in Idiomatic Rust

```mermaid
graph TD
    subgraph SRP["Single Responsibility (SRP)"]
        D1["SyncPlanner"] --> D2["PlanExecutor"]
        D3["ConflictManager"] --> D1
        D4["StateRepository"] --> D1
        D5["TrashManager"] --> D2
    end

    subgraph OCP["Open/Closed (OCP)"]
        S1["OrganizeStrategy Trait"] --> S2["DateStrategy"]
        S1 --> S3["CameraStrategy"]
        S1 --> S4["CustomTemplateStrategy"]
    end

    subgraph LSP["Liskov Substitution (LSP)"]
        B1["StorageBackend Trait"]
        B2["verify_backend_compliance()"] -.-> B1
    end

    subgraph ISP["Interface Segregation (ISP)"]
        T1["StorageBackend"] --> T2["ReadStorage"]
        T1 --> T3["WriteStorage"]
        T1 --> T4["StreamingStorage"]
        T1 --> T5["MetadataStorage"]
    end

    subgraph DIP["Dependency Inversion (DIP)"]
        P1["DaemonClientPort Trait"]
        P1 --> P2["InProcessDaemonClient"]
        P1 --> P3["CompositeDaemonClient"]
        P1 --> P4["TcpDaemonClient"]
    end
```

---

### 2.1. Single Responsibility Principle (SRP)

> *"A module should be responsible to one, and only one, actor or business concern."*

#### In `cloud_sync_daemon`:
Previously, the daemon engine bundled change detection, decision planning, conflict resolution, I/O transfer execution, and state serialization into a monolithic struct. This was refactored into focused, single-purpose components:

- **`SyncPlanner`** (`src/engine/planner.rs`): Pure calculation engine that compares `local_tree`, `remote_tree`, and `base_state` to produce an immutable `SyncPlan`. It executes no disk or network I/O.
- **`PlanExecutor`** (`src/engine/executor.rs`): Executes the generated `SyncPlan` across thread pools and storage backends.
- **`ConflictManager`** (`src/engine/conflict.rs`): Holds conflicted file records and evaluates resolution strategies (`RenameLocal`, `KeepNewer`, etc.).
- **`TrashManager`** (`src/engine/versioning.rs`): Manages local point-in-time file versioning, trash directory pruning, and retention limits.
- **`StateRepository`** (`src/engine/state_repository.rs`): Handles atomic state serialization, disk saving, and `.bak` corruption recovery.

#### In `cloud_sync_photos`:
The `PhotoLibrary` was decoupled into modular services:
- **`MetadataExtractor`** (`src/metadata.rs`): Reads EXIF/TIFF tags, timestamps, camera models, and GPS coordinates.
- **`PathOrganizer`** (`src/organizer.rs`): Evaluates target directory structures based on pluggable strategies.
- **`CatalogRepository`** (`src/catalog.rs`): Manages the SQLite database transactions for photos, albums, and favorites.
- **`DefaultPhotosService`** (`src/service.rs`): Coordinates scanning, cataloging, and synchronization without implementing low-level metadata or SQL operations directly.

---

### 2.2. Open/Closed Principle (OCP)

> *"Software entities should be open for extension, but closed for modification."*

#### 1. Dynamic Photo Organization Strategies:
Instead of hardcoding `YYYY/MM` path generation inside the photo scanner, `cloud_sync_photos` defines an extensible `OrganizeStrategy` trait:

```rust
pub trait OrganizeStrategy: Send + Sync {
    fn compute_destination(&self, metadata: &PhotoMetadata) -> PathBuf;
}
```
Existing implementations include:
- `DateStrategy`: Groups files by `YYYY/MM`.
- `CameraStrategy`: Groups files by `CameraModel/YYYY`.
- `CustomTemplateStrategy`: Formats paths according to user-defined tokens (e.g. `{year}/{month}/{day}`).
Adding a new strategy (e.g., GPS City/Country grouping) requires implementing `OrganizeStrategy` without touching any existing photo engine code.

#### 2. Composable Storage Middleware Layers:
`cloud_sync_lib` uses the Onion/Decorator pattern to wrap any `StorageBackend` dynamically:
```rust
let client = CloudSyncBuilder::new(raw_backend)
    .with_retry(RetryConfig::default())
    .with_circuit_breaker(CircuitBreakerConfig::default())
    .with_rate_limit(RateLimitConfig::new(10_000_000, 5_000_000))
    .with_metrics()
    .with_logging()
    .build();
```

---

### 2.3. Liskov Substitution Principle (LSP)

> *"Objects in a program should be replaceable with instances of their subtypes without altering the correctness of that program."*

All 17 storage backends (S3, Dropbox, Google Drive, Mega, WebDAV, SFTP, HTTP, Azure, GCS, B2, Box, etc.) implement `StorageBackend`.

To guarantee that every backend adheres strictly to the behavioral specification (e.g., returning `StorageError::NotFound` on missing downloads, idempotent deletions, and proper prefix listing), `cloud_sync_core` provides a standardized compliance test harness:

```rust
#[tokio::test]
async fn test_provider_contract_compliance() {
    let temp_dir = tempfile::tempdir().unwrap();
    let backend = MyCustomProvider::new(creds);
    cloud_sync_core::testing::verify_backend_compliance(&backend, temp_dir.path())
        .await
        .expect("Provider must satisfy LSP contract");
}
```

---

### 2.4. Interface Segregation Principle (ISP)

> *"No client should be forced to depend on methods it does not use."*

In `cloud_sync_core::traits`, storage capabilities are broken down into granular, segregated traits:

- **`ReadStorage`**: `download`, `read_stream`.
- **`WriteStorage`**: `upload`, `write_stream`, `delete`.
- **`StreamingStorage`**: Zero-copy byte stream pipelines.
- **`ResumableStorage`**: Chunked and multipart uploads.
- **`MetadataStorage`**: File attributes, checksums, and MIME types.

The composite `StorageBackend` trait inherits these segregated capabilities, allowing light clients (such as readonly viewers or audit logs) to depend strictly on `ReadStorage` or `DirectoryLister` without requiring write permissions.

---

### 2.5. Dependency Inversion Principle (DIP)

> *"High-level modules should not depend on low-level modules. Both should depend on abstractions."*

#### 1. Daemon Client Abstraction (`DaemonClientPort`):
Tauri desktop commands and Axum UI handlers do not connect directly to raw TCP sockets. Instead, they depend on the abstract `DaemonClientPort` trait:

```rust
#[async_trait]
pub trait DaemonClientPort: Send + Sync {
    async fn send_command(&self, cmd: &str) -> Result<String, DaemonClientError>;
    async fn status(&self) -> Result<String, DaemonClientError>;
    async fn sync(&self) -> Result<String, DaemonClientError>;
}
```

Implementations:
- **`TcpDaemonClient`**: Communicates over `127.0.0.1:8081` TCP socket to an independent background daemon.
- **`InProcessDaemonClient`**: Direct in-memory invocation of the daemon engine (used on Android or single-process desktop mode).
- **`CompositeDaemonClient`**: Automatically attempts TCP socket communication and gracefully falls back to the in-process engine if the daemon is offline.
- **`MockDaemonClient`**: Deterministic socket-free mock for instantaneous UI unit testing.

#### 2. HTTP Transport Injection (`HttpTransport`):
`HttpProvider` accepts a pluggable `HttpTransport` trait:
```rust
pub struct HttpProvider {
    transport: Option<Arc<dyn HttpTransport>>,
    ...
}
```
This enables injecting mocked network layers or custom corporate proxies without requiring live network sockets.

#### 3. Token Provider Injection (`TokenProvider`):
OAuth managers (such as `BoxProvider`) depend on `Arc<dyn TokenProvider>`, decoupling authentication acquisition from cloud storage transfers.

---

## 3. Don't Repeat Yourself (DRY) Patterns

### 3.1. Standardized Provider Builder Macro
Implementing fluent builders across 17 storage providers with common credential settings, custom timeouts, and custom HTTP headers previously resulted in thousands of lines of duplicated boilerplate. 

This was consolidated into the declarative macro `impl_provider_builder!`:

```rust
// In crates/cloud_sync_lib/src/providers/utils.rs:
crate::impl_provider_builder!(HttpProvider, HttpProviderBuilder, HttpCredentials);
crate::impl_provider_builder!(B2Provider, B2ProviderBuilder, B2Credentials);
crate::impl_provider_builder!(AzureBlobProvider, AzureBlobProviderBuilder, AzureBlobCredentials);
```

This single macro automatically generates:
- `with_client_options(credentials, timeout, custom_headers)`
- Standardized fluent builder struct (`<Provider>Builder`)
- Destination prefix handling and default timeouts

### 3.2. Centralized Path Normalization & URL Encoding
Path formatting, Windows/Unix backslash conversions, and RFC 3986 URL encoding are centralized in `cloud_sync_core::path`:
- `normalize_remote_path(path)`: Replaces backslashes, collapses consecutive slashes, and removes leading/trailing delimiters.
- `strip_destination_prefix(path, prefix)`: Handles relative path re-rooting cleanly across all cloud connectors.
- `url_encode(path)`: Shared percent-encoding for REST endpoints.

### 3.3. Standardized HTTP Error Translation
All REST-based providers utilize `translate_http_error(response, provider_name, operation)`:
- Maps `401 / 403` to `StorageError::Authentication`.
- Maps `404` to `StorageError::NotFound`.
- Maps `429` to `StorageError::RateLimited`.
- Maps `500..=599` to `StorageError::TemporaryServer`.
