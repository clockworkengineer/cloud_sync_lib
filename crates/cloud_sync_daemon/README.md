# `cloud_sync_daemon`

A robust background synchronization daemon that watches local folders and orchestrates parallel 3-way synchronization across multiple cloud storage providers.

---

## 1. Overview & Decoupled Engine Architecture

The daemon was refactored under Single Responsibility (SRP) principles, decoupling monolithic sync loops into independent, testable engine components:

1. **`SyncPlanner`** (`src/engine/planner.rs`): Pure calculation engine that compares `local_tree`, `remote_tree`, and `base_state` to produce an immutable `SyncPlan` without executing I/O.
2. **`PlanExecutor`** (`src/engine/executor.rs`): Executes scheduled file transfers, downloads, and deletions across thread pools.
3. **`ConflictManager`** (`src/engine/conflict.rs`): Holds conflict states and executes resolution strategies (`keep-newer`, `keep-local`, `keep-remote`, `rename-local`, `rename-remote`).
4. **`TrashManager`** (`src/engine/versioning.rs`): Staggered file versioning engine archiving older versions before overwrites and pruning expired revisions.
5. **`StateRepository`** (`src/engine/state_repository.rs`): Manages binary `PostcardStateStore` (CSTX v1) catalog persistence with automatic `.bak` atomic crash recovery.
6. **Filesystem Event Observation**: Monitors local directories using the `notify` cross-platform filesystem watcher with debounced event coalescing.
7. **TCP Control Socket**: Listens on `127.0.0.1:8081` for external orchestration by `cloud_sync_ui`, `cloud_sync_tauri`, and `cloud_sync_egui`.

---

## 2. Command Line Interface (CLI)

```bash
cargo run --bin cloud_sync_daemon -- [CONFIG_FILE] [OPTIONS]
```

### CLI Arguments & Options
| Argument / Flag | Description | Default |
| :--- | :--- | :--- |
| `[CONFIG_FILE]` | Path to configuration TOML file. | `private_config.toml` (if exists), else `config.toml` |
| `--log-file <PATH>` | Custom path for the active log sink. | `"daemon.log"` (or config value) |
| `--state-dir <PATH>` | Custom directory for `.sync_state` catalogs. | `"sync_state"` (or config value) |
| `--single-shot` | Executes one complete sync cycle across all backends and exits immediately. | `false` |
| `--dry-run` | Performs reconciliation and logs planned actions without modifying local or remote files. | `false` |
| `--conflict-policy <POL>` | Overrides conflict resolution policy: `newer_wins`, `keep_local`, `keep_remote`, `manual`. | From config |
| `--exclude <PATTERN>` | Additional glob patterns to exclude from synchronization. | None |
| `--pmu-hook` | Enables low-level Hardware Performance Monitoring Unit sync telemetry. | `false` |

---

## 3. Configuration Reference

The daemon reads configuration from TOML (e.g., `config.toml` or `private_config.toml`):

```toml
[sync]
watch_directory = "./watched_folder"
interval_seconds = 30
conflict_policy = "newer_wins"

# Configurable log file output path
log_file = "daemon.log"

# Dedicated directory for state catalogs (isolated from watch_directory)
state_directory = "sync_state"

# Storage provider credentials
[providers.google_drive]
enabled = true
client_id = "..."
client_secret = "..."
refresh_token = "..."
destination_folder = "MySyncFolder"

[providers.dropbox]
enabled = true
client_id = "..."
client_secret = "..."
refresh_token = "..."
destination_folder = "MySyncFolder"

[providers.onedrive]
enabled = true
client_id = "..."
client_secret = "..."
refresh_token = "..."
destination_folder = "MySyncFolder"

[providers.box]
enabled = true
client_id = "..."
client_secret = "..."
refresh_token = "..."
destination_folder = "MySyncFolder"

[providers.webdav]
enabled = false
url = "http://127.0.0.1:8080"
username = "..."
password = "..."

[providers.s3]
enabled = false
bucket = "my-bucket"
region = "us-east-1"
access_key_id = "..."
secret_access_key = "..."
endpoint = "http://127.0.0.1:9000"

[providers.sftp]
enabled = false
host = "127.0.0.1"
port = 22
username = "..."
password = "..."

[providers.nextcloud]
enabled = false
url = "http://127.0.0.1:8080"
username = "..."
app_password = "..."
```

---

## 4. TCP Socket Control Protocol

When running, the daemon listens on `127.0.0.1:8081` (configurable via `CLOUDSYNC_DAEMON_ADDR`). You can interact with it using text commands:

| Command | Response | Description |
| :--- | :--- | :--- |
| `status` | Formatted multi-line text | Reports running state, watch directory, log file, state dir, active providers, and sync progress. |
| `get_log` | `Status: OK\nLog File: "..."\n\n<content>` | Streams the current contents of the active log file. |
| `sync` | `Status: OK` | Initiates an immediate reconciliation pass across all backends. |
| `pause` | `Status: OK` | Pauses filesystem watcher events and scheduled sync cycles. |
| `resume` | `Status: OK` | Resumes automated synchronization. |
| `reload` | `Status: OK` | Reloads configuration files and reinitializes storage backends. |
| `stop` | `Status: OK` | Signals the daemon to shut down cleanly. |

---

## 5. Related Documentation

- [Logging & Diagnostics Guide](../../docs/LOGGING_AND_DIAGNOSTICS.md)
- [State Catalog & Storage Architecture](../../docs/STATE_AND_STORAGE.md)
- [Troubleshooting & Operations Guide](../../docs/TROUBLESHOOTING.md)
- [User Guide](../../docs/USER_GUIDE.md)

---

## Support

If you find this project useful, consider supporting its development:

[![Buy Me A Coffee](https://img.shields.io/badge/Buy%20Me%20A%20Coffee-FFDD00?style=for-the-badge&logo=buy-me-a-coffee&logoColor=black)](https://buymeacoffee.com/roberttizz1)
