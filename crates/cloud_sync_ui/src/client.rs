//! Daemon client gateway port and transport adapters (DIP).

use async_trait::async_trait;
use std::fmt;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

#[derive(Debug)]
pub enum DaemonClientError {
    ConnectionFailed(String),
    Io(std::io::Error),
    Serialization(String),
    CommandFailed(String),
}

impl fmt::Display for DaemonClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ConnectionFailed(msg) => write!(f, "Daemon connection failed: {}", msg),
            Self::Io(e) => write!(f, "I/O error: {}", e),
            Self::Serialization(msg) => write!(f, "Serialization error: {}", msg),
            Self::CommandFailed(msg) => write!(f, "Command execution failed: {}", msg),
        }
    }
}

impl std::error::Error for DaemonClientError {}

impl From<std::io::Error> for DaemonClientError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

/// Granular port for transmitting raw control commands to the daemon (ISP).
#[async_trait]
pub trait DaemonRawCommandPort: Send + Sync {
    /// Sends a raw string command line to the daemon and returns the response.
    async fn send_command(&self, cmd: &str) -> Result<String, DaemonClientError>;
}

/// Granular port for daemon process and sync lifecycle management (ISP).
#[async_trait]
pub trait DaemonLifecyclePort: Send + Sync {
    async fn pause(&self) -> Result<String, DaemonClientError>;
    async fn resume(&self) -> Result<String, DaemonClientError>;
    async fn trigger_sync(&self) -> Result<String, DaemonClientError>;
    async fn reload(&self) -> Result<String, DaemonClientError>;
    async fn stop(&self) -> Result<String, DaemonClientError>;
}

/// Granular port for telemetry, health, and status queries (ISP).
#[async_trait]
pub trait DaemonTelemetryPort: Send + Sync {
    async fn get_status(&self) -> Result<serde_json::Value, DaemonClientError>;
    async fn get_log(&self) -> Result<String, DaemonClientError>;
}

/// Granular port for conflict inspection and resolution (ISP).
#[async_trait]
pub trait DaemonConflictPort: Send + Sync {
    async fn get_plan(&self) -> Result<serde_json::Value, DaemonClientError>;
    async fn resolve_conflict(
        &self,
        rel_path: &str,
        choice: &str,
    ) -> Result<String, DaemonClientError>;
}

#[async_trait]
impl<T: DaemonRawCommandPort + ?Sized> DaemonLifecyclePort for T {
    async fn pause(&self) -> Result<String, DaemonClientError> {
        self.send_command("pause").await
    }
    async fn resume(&self) -> Result<String, DaemonClientError> {
        self.send_command("resume").await
    }
    async fn trigger_sync(&self) -> Result<String, DaemonClientError> {
        self.send_command("sync").await
    }
    async fn reload(&self) -> Result<String, DaemonClientError> {
        self.send_command("reload").await
    }
    async fn stop(&self) -> Result<String, DaemonClientError> {
        self.send_command("stop").await
    }
}

#[async_trait]
impl<T: DaemonRawCommandPort + ?Sized> DaemonTelemetryPort for T {
    async fn get_status(&self) -> Result<serde_json::Value, DaemonClientError> {
        let raw = self.send_command("status").await?;
        let parsed = crate::parser::parse_status(&raw);
        Ok(serde_json::to_value(parsed)
            .map_err(|e| DaemonClientError::Serialization(e.to_string()))?)
    }
    async fn get_log(&self) -> Result<String, DaemonClientError> {
        self.send_command("get_log").await
    }
}

#[async_trait]
impl<T: DaemonRawCommandPort + ?Sized> DaemonConflictPort for T {
    async fn get_plan(&self) -> Result<serde_json::Value, DaemonClientError> {
        let raw = self.send_command("get_plan").await?;
        serde_json::from_str(&raw).map_err(|e| DaemonClientError::Serialization(e.to_string()))
    }
    async fn resolve_conflict(
        &self,
        rel_path: &str,
        choice: &str,
    ) -> Result<String, DaemonClientError> {
        self.send_command(&format!("resolve_conflict {} {}", rel_path, choice))
            .await
    }
}

/// Abstract gateway port uniting all segregated client capabilities (DIP & ISP).
pub trait DaemonClientPort:
    DaemonRawCommandPort + DaemonLifecyclePort + DaemonTelemetryPort + DaemonConflictPort
{
}

impl<T> DaemonClientPort for T where
    T: DaemonRawCommandPort
        + DaemonLifecyclePort
        + DaemonTelemetryPort
        + DaemonConflictPort
        + ?Sized
{
}

/// Standard production client communicating with daemon over a TCP socket.
#[derive(Clone, Debug)]
pub struct TcpDaemonClient {
    addr: String,
}

impl TcpDaemonClient {
    pub fn new(addr: impl Into<String>) -> Self {
        Self { addr: addr.into() }
    }

    pub fn addr(&self) -> &str {
        &self.addr
    }

    pub async fn send_command(&self, cmd: &str) -> Result<String, DaemonClientError> {
        DaemonRawCommandPort::send_command(self, cmd).await
    }
}

#[async_trait]
impl DaemonRawCommandPort for TcpDaemonClient {
    async fn send_command(&self, cmd: &str) -> Result<String, DaemonClientError> {
        let mut stream = TcpStream::connect(&self.addr)
            .await
            .map_err(|e| DaemonClientError::ConnectionFailed(e.to_string()))?;
        stream.write_all(format!("{}\n", cmd).as_bytes()).await?;
        stream.flush().await?;

        let mut response = String::new();
        stream.read_to_string(&mut response).await?;
        Ok(response)
    }
}

#[async_trait]
impl<T: DaemonRawCommandPort + ?Sized> DaemonRawCommandPort for Arc<T> {
    async fn send_command(&self, cmd: &str) -> Result<String, DaemonClientError> {
        (**self).send_command(cmd).await
    }
}

/// Mock command handler closure type.
pub type MockCommandHandler = Box<dyn Fn(&str) -> Result<String, DaemonClientError> + Send + Sync>;

/// Mock daemon client for offline presentation and integration testing without sockets.
pub struct MockDaemonClient {
    handler: MockCommandHandler,
}

impl MockDaemonClient {
    pub fn new<F>(handler: F) -> Self
    where
        F: Fn(&str) -> Result<String, DaemonClientError> + Send + Sync + 'static,
    {
        Self {
            handler: Box::new(handler),
        }
    }
}

#[async_trait]
impl DaemonRawCommandPort for MockDaemonClient {
    async fn send_command(&self, cmd: &str) -> Result<String, DaemonClientError> {
        (self.handler)(cmd)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_daemon_client_error_display() {
        let e1 = DaemonClientError::ConnectionFailed("refused".into());
        assert!(format!("{}", e1).contains("refused"));

        let e2 = DaemonClientError::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "not found",
        ));
        assert!(format!("{}", e2).contains("not found"));

        let e3 = DaemonClientError::Serialization("bad json".into());
        assert!(format!("{}", e3).contains("bad json"));

        let e4 = DaemonClientError::CommandFailed("syntax error".into());
        assert!(format!("{}", e4).contains("syntax error"));
    }

    #[tokio::test]
    async fn test_mock_daemon_client_and_arc() {
        let mock = MockDaemonClient::new(|cmd| match cmd {
            "status" => Ok("Status: OK\nPaused: false\nWatch Directory: \"/tmp\"\n".into()),
            "get_plan" => Ok(r#"{"actions":[]}"#.into()),
            "sync" => Ok("Sync started".into()),
            "pause" => Ok("Paused".into()),
            "resume" => Ok("Resumed".into()),
            c if c.starts_with("resolve_conflict") => Ok("Resolved".into()),
            _ => Err(DaemonClientError::CommandFailed("unknown".into())),
        });

        let client: Arc<dyn DaemonClientPort> = Arc::new(mock);

        let status = client.get_status().await.unwrap();
        assert_eq!(status["paused"], false);

        let plan = client.get_plan().await.unwrap();
        assert_eq!(plan["actions"], serde_json::json!([]));

        assert_eq!(client.trigger_sync().await.unwrap(), "Sync started");
        assert_eq!(client.pause().await.unwrap(), "Paused");
        assert_eq!(client.resume().await.unwrap(), "Resumed");
        assert_eq!(
            client.resolve_conflict("file.txt", "local").await.unwrap(),
            "Resolved"
        );
    }

    #[test]
    fn test_tcp_daemon_client_addr() {
        let client = TcpDaemonClient::new("127.0.0.1:8080");
        assert_eq!(client.addr(), "127.0.0.1:8080");
    }
}
