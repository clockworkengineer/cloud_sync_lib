use chrono::{NaiveDate, TimeZone, Utc};
use clap::Parser;
use cloud_sync_photos::cli::{AlbumAction, Cli, Commands};
use cloud_sync_photos::config::{instantiate_backend, PhotosConfig};
use cloud_sync_photos::engine::PhotoLibrary;
use cloud_sync_photos::models::SearchFilter;
use std::path::{Path, PathBuf};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt::init();
    let args = Cli::parse();
    run_cli(args).await
}

pub async fn run_cli(args: Cli) -> Result<(), Box<dyn std::error::Error>> {
    let config_path = PathBuf::from(&args.config);
    let config = if config_path.exists() {
        PhotosConfig::load_from_file(&config_path).unwrap_or_else(|_| PhotosConfig::default())
    } else {
        let def = PhotosConfig::default();
        let _ = def.save_to_file(&config_path);
        def
    };

    let catalog_path = PathBuf::from(&args.catalog);

    let backend = instantiate_backend(&config.destination_provider, &config.provider_settings)
        .await
        .map_err(|e| {
            format!(
                "Failed to initialize cloud backend {}: {}",
                config.destination_provider, e
            )
        })?;

    let library = PhotoLibrary::new(
        backend,
        &config.destination_folder,
        catalog_path,
        config.strategy,
    )
    .await
    .map_err(|e| format!("Failed to create photo library: {}", e))?;

    match args.command {
        Commands::Sync(sync_args) => {
            let source_dir = sync_args.source.as_deref().unwrap_or(&config.source_folder);
            println!(
                "📸 Syncing photos from {} to {} ({})",
                source_dir, config.destination_provider, config.destination_folder
            );
            let res = library.sync_folder(Path::new(source_dir)).await?;
            println!("\n✅ Sync Complete:");
            println!("   Scanned files: {}", res.files_scanned);
            println!("   Uploaded new:  {}", res.files_imported);
            println!("   Skipped dupes: {}", res.files_skipped_duplicates);
            println!(
                "   Data uploaded: {:.2} MB",
                res.bytes_uploaded as f64 / (1024.0 * 1024.0)
            );
            if !res.errors.is_empty() {
                println!("   Errors encountered: {}", res.errors.len());
                for err in res.errors.iter().take(5) {
                    println!("     - {}", err);
                }
            }
        }
        Commands::Timeline => {
            let timeline = library.get_timeline().await;
            println!("📅 Google Photos Timeline ({} periods)", timeline.len());
            for group in timeline {
                println!(
                    "\n━━━ {} ({} items) ━━━",
                    group.display_title,
                    group.items.len()
                );
                for item in group.items.iter().take(10) {
                    let fav = if item.is_favorite { " ⭐" } else { "" };
                    let cam = item
                        .exif
                        .model
                        .as_deref()
                        .map(|m| format!(" [{}]", m))
                        .unwrap_or_default();
                    println!(
                        "  • {} ({} KB) - {}{}{}",
                        item.file_name,
                        item.size_bytes / 1024,
                        item.date_taken.format("%Y-%m-%d %H:%M"),
                        cam,
                        fav
                    );
                }
                if group.items.len() > 10 {
                    println!("    ... and {} more", group.items.len() - 10);
                }
            }
        }
        Commands::List(list_args) => {
            let cat = library.catalog();
            let cat_lock = cat.read().await;
            let mut items: Vec<_> = cat_lock.items.values().collect();
            items.sort_by_key(|a| std::cmp::Reverse(a.date_taken));

            println!("📋 Media Items (Showing up to {}):", list_args.limit);
            for item in items
                .iter()
                .filter(|i| !list_args.favorites_only || i.is_favorite)
                .take(list_args.limit)
            {
                let fav = if item.is_favorite { " ⭐" } else { "" };
                println!(
                    "  [{}] {} | {:.2} MB | {}{}",
                    item.id,
                    item.file_name,
                    item.size_bytes as f64 / (1024.0 * 1024.0),
                    item.date_taken.format("%Y-%m-%d %H:%M"),
                    fav
                );
            }
        }
        Commands::Search(search_args) => {
            let mut filter = SearchFilter {
                query: search_args.query,
                camera_model: search_args.camera,
                favorite_only: search_args.favorites_only,
                ..Default::default()
            };
            if let Some(ref s) = search_args.start_date {
                if let Ok(d) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
                    filter.start_date =
                        Some(Utc.from_utc_datetime(&d.and_hms_opt(0, 0, 0).unwrap()));
                }
            }
            if let Some(ref e) = search_args.end_date {
                if let Ok(d) = NaiveDate::parse_from_str(e, "%Y-%m-%d") {
                    filter.end_date =
                        Some(Utc.from_utc_datetime(&d.and_hms_opt(23, 59, 59).unwrap()));
                }
            }

            let results = library.search(&filter).await;
            println!("🔍 Search Results ({} matches):", results.len());
            for item in results.iter().take(20) {
                let fav = if item.is_favorite { " ⭐" } else { "" };
                println!(
                    "  • {} | {} KB | {}{}",
                    item.file_name,
                    item.size_bytes / 1024,
                    item.date_taken.format("%Y-%m-%d %H:%M"),
                    fav
                );
            }
        }
        Commands::Album(album_args) => match album_args.action {
            AlbumAction::List => {
                let cat = library.catalog();
                let cat_lock = cat.read().await;
                println!("📁 Virtual Albums ({} albums):", cat_lock.albums.len());
                for album in cat_lock.albums.values() {
                    println!(
                        "  • {} (ID: {}) - {} photos",
                        album.name,
                        album.id,
                        album.item_ids.len()
                    );
                    if let Some(ref desc) = album.description {
                        println!("    {}", desc);
                    }
                }
            }
            AlbumAction::Create { name, description } => {
                let id = library.create_album(name.clone(), description).await;
                println!("✅ Created album '{}' (ID: {})", name, id);
            }
            AlbumAction::Add { album_id, item_ids } => {
                let ok = library.add_to_album(&album_id, &item_ids).await;
                if ok {
                    println!("✅ Added {} items to album {}", item_ids.len(), album_id);
                } else {
                    println!("❌ Album not found: {}", album_id);
                }
            }
        },
        Commands::Favorite { item_id } => {
            let status = library.toggle_favorite(&item_id).await;
            match status {
                Some(fav) => println!(
                    "⭐ Favorite status for {}: {}",
                    item_id,
                    if fav {
                        "Marked Favorite"
                    } else {
                        "Unfavorited"
                    }
                ),
                None => println!("❌ Item not found: {}", item_id),
            }
        }
        Commands::Stats => {
            let stats = library.get_stats().await;
            println!("📊 Photo Library Stats:");
            println!("   Total items:    {}", stats.total_items);
            println!("   Photos:         {}", stats.photo_count);
            println!("   Videos:         {}", stats.video_count);
            println!("   Favorites:      {}", stats.favorites_count);
            println!("   Albums:         {}", stats.albums_count);
            println!(
                "   Total Storage:  {:.2} MB",
                stats.total_bytes as f64 / (1024.0 * 1024.0)
            );
            if let Some(old) = stats.oldest_date {
                println!("   Oldest photo:   {}", old.format("%Y-%m-%d %H:%M"));
            }
            if let Some(new) = stats.newest_date {
                println!("   Newest photo:   {}", new.format("%Y-%m-%d %H:%M"));
            }
        }
        Commands::PullCatalog => {
            library.pull_remote_catalog().await?;
            println!("✅ Successfully pulled and merged remote catalog.");
        }
        Commands::PushCatalog => {
            library.push_remote_catalog().await?;
            println!("✅ Successfully pushed catalog to cloud storage.");
        }
        Commands::Download { item_id, output } => {
            library.download_item(&item_id, Path::new(&output)).await?;
            println!("✅ Downloaded photo {} to {}", item_id, output);
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cloud_sync_photos::cli::*;
    use cloud_sync_photos::organizer::OrganizeStrategy;
    use std::fs;
    use tempfile::tempdir;

    #[tokio::test]
    async fn test_run_cli_all_commands() {
        let temp = tempdir().unwrap();
        let src_dir = temp.path().join("source");
        let dest_dir = temp.path().join("dest");
        fs::create_dir_all(&src_dir).unwrap();
        fs::create_dir_all(&dest_dir).unwrap();

        // create fake photo
        fs::write(src_dir.join("pic1.jpg"), b"fake jpeg content").unwrap();

        let cfg_path = temp.path().join("test_photos_cfg.toml");
        let cat_path = temp.path().join("test_catalog.json");

        let mut cfg = PhotosConfig {
            source_folder: src_dir.to_str().unwrap().to_string(),
            destination_folder: "photos".to_string(),
            destination_provider: "local".to_string(),
            strategy: OrganizeStrategy::Flat,
            ..Default::default()
        };
        cfg.provider_settings
            .insert("root".to_string(), dest_dir.to_str().unwrap().to_string());
        cfg.save_to_file(&cfg_path).unwrap();

        let cfg_str = cfg_path.to_str().unwrap().to_string();
        let cat_str = cat_path.to_str().unwrap().to_string();

        // 1. Sync
        let sync_cli = Cli {
            config: cfg_str.clone(),
            catalog: cat_str.clone(),
            command: Commands::Sync(SyncArgs {
                source: None,
                destination: None,
            }),
        };
        assert!(run_cli(sync_cli).await.is_ok());

        // 2. Stats
        let stats_cli = Cli {
            config: cfg_str.clone(),
            catalog: cat_str.clone(),
            command: Commands::Stats,
        };
        assert!(run_cli(stats_cli).await.is_ok());

        // 3. Timeline
        let timeline_cli = Cli {
            config: cfg_str.clone(),
            catalog: cat_str.clone(),
            command: Commands::Timeline,
        };
        assert!(run_cli(timeline_cli).await.is_ok());

        // 3b. List
        let list_cli = Cli {
            config: cfg_str.clone(),
            catalog: cat_str.clone(),
            command: Commands::List(ListArgs {
                limit: 10,
                favorites_only: false,
            }),
        };
        assert!(run_cli(list_cli).await.is_ok());

        // 4. Albums - Create
        let album_create_cli = Cli {
            config: cfg_str.clone(),
            catalog: cat_str.clone(),
            command: Commands::Album(AlbumArgs {
                action: AlbumAction::Create {
                    name: "Summer".into(),
                    description: Some("Vacation".into()),
                },
            }),
        };
        assert!(run_cli(album_create_cli).await.is_ok());

        // 5. Albums - List
        let album_list_cli = Cli {
            config: cfg_str.clone(),
            catalog: cat_str.clone(),
            command: Commands::Album(AlbumArgs {
                action: AlbumAction::List,
            }),
        };
        assert!(run_cli(album_list_cli).await.is_ok());

        // 6. Albums - Add
        let album_add_cli = Cli {
            config: cfg_str.clone(),
            catalog: cat_str.clone(),
            command: Commands::Album(AlbumArgs {
                action: AlbumAction::Add {
                    album_id: "non-existent".into(),
                    item_ids: vec!["item1".into()],
                },
            }),
        };
        assert!(run_cli(album_add_cli).await.is_ok());

        // 7. Search
        let search_cli = Cli {
            config: cfg_str.clone(),
            catalog: cat_str.clone(),
            command: Commands::Search(SearchArgs {
                query: Some("pic1".into()),
                camera: None,
                favorites_only: false,
                start_date: Some("2026-01-01".into()),
                end_date: Some("2026-12-31".into()),
            }),
        };
        assert!(run_cli(search_cli).await.is_ok());

        // 8. Favorite
        let fav_cli = Cli {
            config: cfg_str.clone(),
            catalog: cat_str.clone(),
            command: Commands::Favorite {
                item_id: "non-existent".into(),
            },
        };
        assert!(run_cli(fav_cli).await.is_ok());

        // 9. Push & Pull catalog
        let push_cli = Cli {
            config: cfg_str.clone(),
            catalog: cat_str.clone(),
            command: Commands::PushCatalog,
        };
        assert!(run_cli(push_cli).await.is_ok());

        let pull_cli = Cli {
            config: cfg_str.clone(),
            catalog: cat_str.clone(),
            command: Commands::PullCatalog,
        };
        assert!(run_cli(pull_cli).await.is_ok());

        // 10. Download
        let dl_dest = temp.path().join("downloaded.jpg");
        let dl_cli = Cli {
            config: cfg_str.clone(),
            catalog: cat_str.clone(),
            command: Commands::Download {
                item_id: "non-existent".into(),
                output: dl_dest.to_str().unwrap().to_string(),
            },
        };
        // Expected error since item does not exist
        assert!(run_cli(dl_cli).await.is_err());
    }
}
