# Cloud Sync REST API Reference

**Base URL:** `http://127.0.0.1:8082`  
**Protocol:** HTTP/1.1 (JSON & Server-Sent Events)  
**Service:** `cloud_sync_ui` (Axum Web Server & API Gateway)  

---

## 1. Overview & Conventions

The `cloud_sync_ui` service exposes an HTTP REST API on port `8082` to monitor and control background synchronization, inspect logs, browse local and remote storage paths, and manage the Photos Hub library.

### Security Boundary
By default, the server binds to `127.0.0.1:8082` for local loopback IPC. Endpoints accept and return `application/json` unless otherwise specified.

### Error Response Format
When an operation fails, endpoints return a standard error JSON structure:

```json
{
  "error": "Descriptive human-readable error message"
}
```

---

## 2. Core Daemon & Sync Control Endpoints

### 2.1. Get Daemon Status
Retrieves current runtime synchronization state, active storage backends, and watch directory.

- **URL:** `/api/status`
- **Method:** `GET`
- **Response (200 OK):**
```json
{
  "watch_directory": "C:\\Users\\User\\CloudSync",
  "backends": [
    {
      "name": "GoogleDrive",
      "status": "ok"
    },
    {
      "name": "LocalBackup",
      "status": "ok"
    }
  ],
  "syncing": false,
  "paused": false,
  "last_sync": "2026-11-30T17:00:00Z"
}
```

---

### 2.2. Trigger Synchronization
Forces an immediate synchronization pass across all configured and enabled backends.

- **URL:** `/api/sync`
- **Method:** `POST`
- **Response (200 OK):**
```json
{
  "status": "Sync initiated"
}
```

---

### 2.3. Pause / Resume Synchronization
Temporarily suspends or resumes automatic file watching and periodic sync passes.

- **URL:** `/api/pause` | `/api/resume`
- **Method:** `POST`
- **Response (200 OK):**
```json
{
  "status": "Paused"
}
```
*(or `"status": "Resumed"`)*

---

### 2.4. Stop Daemon
Initiates a graceful shutdown of the background daemon service.

- **URL:** `/api/stop`
- **Method:** `POST`
- **Response (200 OK):**
```json
{
  "status": "Stopped"
}
```

---

### 2.5. Reload Configuration
Instructs the running daemon to reload settings from `config.toml` or `private_config.toml` without restarting the process.

- **URL:** `/api/reload`
- **Method:** `POST`
- **Response (200 OK):**
```json
{
  "status": "Reloaded"
}
```

---

### 2.6. Conflict Management

#### List Active Conflicts
- **URL:** `/api/conflicts`
- **Method:** `GET`
- **Response (200 OK):**
```json
[
  {
    "path": "documents/report.docx",
    "reason": "ModifiedBoth",
    "local_modified": "2026-11-30T16:30:00Z",
    "remote_modified": "2026-11-30T16:32:00Z"
  }
]
```

#### Resolve Conflict
- **URL:** `/api/resolve_conflict`
- **Method:** `POST`
- **Payload:**
```json
{
  "path": "documents/report.docx",
  "resolution": "keep-newer"
}
```
*Resolution options:* `"keep-local"`, `"keep-remote"`, `"keep-newer"`, `"rename-local"`, `"rename-remote"`.

---

### 2.7. Configuration Inspection & Update

#### Get Configuration
- **URL:** `/api/config`
- **Method:** `GET`
- **Response (200 OK):** Returns sanitized active `AppConfig` JSON.

#### Update Configuration
- **URL:** `/api/config`
- **Method:** `POST`
- **Payload:** Full or partial JSON configuration matching `AppConfig`.

---

### 2.8. Log Inspection & Streaming

#### Get Recent Logs
- **URL:** `/api/logs?lines=100`
- **Method:** `GET`
- **Response (200 OK):** Plain text or JSON log lines from `daemon.log`.

#### Server-Sent Events (SSE) Log Stream
- **URL:** `/api/logs/stream`
- **Method:** `GET`
- **Content-Type:** `text/event-stream`
- **Description:** Real-time push stream of log entries emitted by the daemon.

---

### 2.9. Filesystem & Cloud Transfer Operations

#### Browse Directory
- **URL:** `/api/browse?path=<folder_path>`
- **Method:** `GET`
- **Response (200 OK):**
```json
{
  "current": "C:\\Users\\User\\Documents",
  "parent": "C:\\Users\\User",
  "directories": ["Photos", "Work"],
  "files": [
    {
      "name": "notes.txt",
      "size": 1024,
      "modified": "2026-11-30T12:00:00Z"
    }
  ]
}
```

#### Create Local Directory
- **URL:** `/api/mkdir`
- **Method:** `POST`
- **Payload:**
```json
{
  "path": "C:\\Users\\User\\CloudSync\\NewFolder"
}
```

#### Direct Cloud-to-Cloud Transfer
- **URL:** `/api/transfer`
- **Method:** `POST`
- **Payload:**
```json
{
  "source_backend": "GoogleDrive",
  "source_path": "archives/project.zip",
  "destination_backend": "BackblazeB2",
  "destination_path": "backups/project.zip"
}
```

---

## 3. Photos Hub Endpoints

The Photos Hub subsystem provides an automated photo organization and chronological timeline engine.

### 3.1. Get / Save Photos Configuration
- **URL:** `/api/photos/config`
- **Method:** `GET` | `POST`
- **Payload (POST):**
```json
{
  "source_folder": "C:\\Users\\User\\Pictures\\Camera",
  "destination_folder": "C:\\Users\\User\\Pictures\\Organized",
  "strategy": "Date",
  "auto_sync": true
}
```
*Strategies supported:* `"Date"` (`YYYY/MM`), `"Camera"` (`CameraModel/YYYY`), `"CustomTemplate"` (`{year}/{month}/{day}`).

---

### 3.2. Trigger Photos Sync
Scans the source directory, extracts EXIF metadata, deduplicates by content hash, re-organizes files, and updates the SQLite catalog.

- **URL:** `/api/photos/sync`
- **Method:** `POST`
- **Response (200 OK):**
```json
{
  "files_scanned": 120,
  "files_imported": 45,
  "duplicates_skipped": 75,
  "errors": 0
}
```

---

### 3.3. Get Photo Statistics
- **URL:** `/api/photos/stats`
- **Method:** `GET`
- **Response (200 OK):**
```json
{
  "total_photos": 450,
  "total_videos": 32,
  "total_size_bytes": 1428571428,
  "albums_count": 8,
  "favorites_count": 42
}
```

---

### 3.4. Get Chronological Timeline
Returns photos grouped by year and month.

- **URL:** `/api/photos/timeline`
- **Method:** `GET`
- **Response (200 OK):**
```json
[
  {
    "year": 2026,
    "month": 11,
    "count": 64,
    "items": [
      {
        "id": "abc123hash",
        "filename": "IMG_20261120_142310.jpg",
        "date_taken": "2026-11-20T14:23:10Z",
        "camera_model": "Pixel 9 Pro",
        "is_favorite": true
      }
    ]
  }
]
```

---

### 3.5. List Photos (Paginated)
- **URL:** `/api/photos/list?offset=0&limit=50`
- **Method:** `GET`
- **Response (200 OK):** Array of photo metadata records.

---

### 3.6. Search Photos
- **URL:** `/api/photos/search`
- **Method:** `POST`
- **Payload:**
```json
{
  "query": "Vacation",
  "start_date": "2026-06-01T00:00:00Z",
  "end_date": "2026-08-31T23:59:59Z",
  "favorites_only": true
}
```

---

### 3.7. Albums Management

#### List Albums
- **URL:** `/api/photos/albums`
- **Method:** `GET`
- **Response (200 OK):**
```json
[
  {
    "id": "album_123",
    "name": "Summer 2026",
    "photo_count": 88
  }
]
```

#### Create Album
- **URL:** `/api/photos/albums`
- **Method:** `POST`
- **Payload:**
```json
{
  "name": "Summer 2026"
}
```

#### Add Photo to Album
- **URL:** `/api/photos/albums/album_123/photos`
- **Method:** `POST`
- **Payload:**
```json
{
  "photo_id": "abc123hash"
}
```

---

### 3.8. Toggle Favorite
- **URL:** `/api/photos/favorite`
- **Method:** `POST`
- **Payload:**
```json
{
  "photo_id": "abc123hash",
  "favorite": true
}
```
