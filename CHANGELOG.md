# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.4.0] - 2026-11-30

### Added
- **SOLID Architectural Refactoring**:
  - Decoupled `cloud_sync_daemon` into single-purpose components: `SyncPlanner` (decision planning), `PlanExecutor` (transfer execution), `ConflictManager` (conflict arbitration), `TrashManager` (file versioning), `StateRepository` (catalog persistence), and `ProcessLifecycle`.
  - Decoupled `cloud_sync_photos` into `MetadataExtractor`, `PathOrganizer`, `CatalogRepository`, `DefaultPhotosService`, and `PhotosServicePort`.
  - Introduced dynamic strategy pattern (`OrganizeStrategy`) supporting `DateStrategy`, `CameraStrategy`, and `CustomTemplateStrategy`.
- **DRY Builder Generation**:
  - Declarative macro `impl_provider_builder!` standardizing fluent builder construction across all 17 cloud storage backends.
  - Unified path normalization, destination prefix stripping, and URL encoding utilities in `cloud_sync_core` and `providers::utils`.
- **REST Protocol Mocking & Testing**:
  - Integration mock suite (`tests/provider_mock_tests.rs`) using `wiremock` covering Azure Blob, Backblaze B2, Google Cloud Storage, Box, IPFS, pCloud, and HTTP autoindex servers.
  - Achieved **100% test pass rate** with 128+ passing tests across all 9 crates and ~68% workspace-wide line coverage.
- **Photos Hub Web & IPC Integration**:
  - Full Axum route handlers for Photos Hub (`/api/photos/*`) in `cloud_sync_ui`.
  - Direct Tauri IPC commands and `CompositeDaemonClient` with seamless in-process fallback in `cloud_sync_tauri`.
- **New Technical Documentation**:
  - `docs/REST_API_REFERENCE.md`: Complete OpenAPI/REST specification for `cloud_sync_ui` (:8082).
  - `docs/SOLID_AND_DRY_ARCHITECTURE.md`: Exhaustive architectural whitepaper on SOLID & DRY patterns in Rust.
  - `docs/TESTING_AND_MOCKING_GUIDE.md`: Comprehensive testing manual for unit tests, contract harnesses, and `llvm-cov`.
  - Updated `docs/CODE_COVERAGE.md` with verified metrics across all modules.

### Changed
- Standardized all workspace crate versions to `0.4.0`.
- Abstracted daemon socket communication behind `DaemonClientPort` trait (DIP).
- Enhanced path sanitization and offline log path discovery in `cloud_sync_std`.

### Fixed
- Mega provider error reporting during manual syncs and diagnostic checks for `EBLOCKED (-16)` administrative holds.
- Web UI port 8082 collision and connection failure troubleshooting.
- pCloud integer timestamp decoding and B2 bucket ID resolution in offline mock environments.

## [0.3.0] - 2026-10-31

### Added
- `cloud_sync_photos`: Google Photos equivalence engine with EXIF metadata parsing, chronological timeline, virtual albums, and CLI.
- `cloud_sync_tauri`: Cross-platform Tauri 2.0 desktop shell and Android mobile architecture.
- `cloud_sync_backup`: Unidirectional periodic and single-shot backup client.
- `UnionBackend` (multi-cloud pooling, failover, mirroring) and `ChunkerBackend` (transparent large-file chunking).
- Postcard binary catalog persistence (CSTX v1 format) with CRC32 integrity verification in isolated `sync_state/` directory.

## [0.2.0] - 2026-09-19

### Added
- Standardized Cargo workspace dependency and metadata inheritance across all 8 crates (`version.workspace = true`, etc.).
- Complete CI/CD GitHub Actions workflows for continuous integration, multi-platform matrix testing, and automated release builds.
- Local developer check scripts (`scripts/check.ps1` and `scripts/check.sh`).
- GitHub issue templates for bug reports, feature requests, and pull request template.
- `.editorconfig` and `.gitattributes` for cross-platform repository consistency.
- Standard documentation: `CONTRIBUTING.md`, `SECURITY.md`, and `CHANGELOG.md`.
- `config.toml.example` configuration template.

### Fixed
- Fixed binary verifiers macro collision (`pub mod common`) in `crates/cloud_sync_daemon/src/bin/common.rs`.
- Fixed field borrowing issue on `config.credentials` in verifier binary generation macro.
- Resolved Tauri build script workspace path traversal and added `--all-features` flag to daemon sidecar packaging.
- Fixed `float_literal_f32_fallback` warnings in `cloud_sync_egui`.
- Cleaned and eliminated all Clippy warnings under strict `-D warnings`.
- Corrected MSRV compatibility on `Option::map_or` across daemon services.
- Removed hardcoded developer absolute paths across all documentation and READMEs.
- Sanitized credentials in `config.toml` and updated `.gitignore` for local credential protection.

### Changed
- Standardized crate versions to `0.2.0`.
- Tauri application bundle target broadened to `"all"`.

## [0.1.1] - Prior Release

- Initial multi-crate workspace structure supporting cloud storage synchronization.
