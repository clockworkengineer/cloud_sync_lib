//! Standalone diagnostic utility to verify the status of all configured backends.

#[path = "../config.rs"]
pub mod config;

#[path = "common.rs"]
pub mod common;

#[allow(unused_imports)]
use cloud_sync_lib::providers::*;
use cloud_sync_lib::StorageBackend;

#[allow(dead_code)]
async fn check_provider(name: &str, provider: &dyn StorageBackend) {
    print!("{}: ", name);
    match provider.list("").await {
        Ok(_) => {
            println!("YES");
        }
        Err(e) => {
            println!("NO ({})", e);
        }
    }
}

#[tokio::main]
#[allow(unused_variables)]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config_file = common::resolve_config_file();
    let config = config::load_or_create_config(config_file).await?;

    println!("Checking status of configured backends...\n");

    for (creds, _root) in config.enabled_credentials() {
        let name = creds.display_name();
        let provider = cloud_sync_lib::BackendRegistry::build(creds);
        check_provider(name, provider.as_ref()).await;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_check_provider_sim() {
        let creds = cloud_sync_lib::BackendCredentials::HTTP(cloud_sync_lib::HttpCredentials {
            url: "http://127.0.0.1:9".to_string(),
            username: None,
            password: None,
            bearer_token: None,
            common: Default::default(),
        });
        let provider = cloud_sync_lib::BackendRegistry::build(creds);
        check_provider("http", provider.as_ref()).await;
    }
}
