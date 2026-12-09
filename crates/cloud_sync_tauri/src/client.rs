//! In-process and transport-agnostic daemon client adapters (DIP & LSP).

use async_trait::async_trait;
use cloud_sync_ui::client::{DaemonClientError, DaemonRawCommandPort, TcpDaemonClient};
use std::sync::Arc;
use tokio::sync::{mpsc, Mutex};

/// In-process client adapter executing daemon commands directly without TCP sockets (LSP).
pub struct InProcessDaemonClient {
    state: Arc<Mutex<cloud_sync_daemon::DaemonState>>,
    shutdown_tx: mpsc::Sender<()>,
}

impl InProcessDaemonClient {
    pub fn new(
        state: Arc<Mutex<cloud_sync_daemon::DaemonState>>,
        shutdown_tx: mpsc::Sender<()>,
    ) -> Self {
        Self { state, shutdown_tx }
    }
}

#[async_trait]
impl DaemonRawCommandPort for InProcessDaemonClient {
    async fn send_command(&self, cmd: &str) -> Result<String, DaemonClientError> {
        let resp =
            cloud_sync_daemon::control::handle_control_command(cmd, &self.state, &self.shutdown_tx)
                .await;
        Ok(resp)
    }
}

/// Composite client that attempts TCP communication first and transparently falls back
/// to an in-process sync engine if the daemon sidecar is offline (DIP & OCP).
pub struct CompositeDaemonClient {
    tcp_client: TcpDaemonClient,
    in_process: Option<InProcessDaemonClient>,
}

impl CompositeDaemonClient {
    pub fn new(tcp_addr: impl Into<String>, in_process: Option<InProcessDaemonClient>) -> Self {
        Self {
            tcp_client: TcpDaemonClient::new(tcp_addr),
            in_process,
        }
    }
}

#[async_trait]
impl DaemonRawCommandPort for CompositeDaemonClient {
    async fn send_command(&self, cmd: &str) -> Result<String, DaemonClientError> {
        match self.tcp_client.send_command(cmd).await {
            Ok(resp) => Ok(resp),
            Err(e) => {
                if let Some(ref in_proc) = self.in_process {
                    in_proc.send_command(cmd).await
                } else {
                    Err(e)
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cloud_sync_daemon::DaemonState;

    #[tokio::test]
    async fn test_in_process_and_composite_daemon_client() {
        let (tx, _rx) = mpsc::channel(1);
        let state = Arc::new(Mutex::new(DaemonState::default()));
        let in_proc = InProcessDaemonClient::new(state, tx);

        // Test in-process command
        let resp = in_proc
            .send_command("status")
            .await
            .expect("in-process status");
        assert!(resp.contains("Syncing:"));

        // Test composite fallback to in-process when TCP fails
        let composite = CompositeDaemonClient::new("127.0.0.1:59999", Some(in_proc));
        let comp_resp = composite
            .send_command("status")
            .await
            .expect("composite status fallback");
        assert!(comp_resp.contains("Syncing:"));

        // Test composite with no fallback when TCP fails
        let no_fallback = CompositeDaemonClient::new("127.0.0.1:59999", None);
        assert!(no_fallback.send_command("status").await.is_err());
    }
}
