use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let workspace_frontend = manifest_dir.join("../cloud_sync_ui/frontend");
    let in_workspace = workspace_frontend.is_dir();

    // Rerun build.rs if daemon or lib source changes (when building inside the workspace)
    if in_workspace {
        println!("cargo:rerun-if-changed=../cloud_sync_daemon/src");
        println!("cargo:rerun-if-changed=../cloud_sync_lib/src");
    }

    // Resolve frontendDist for standalone / crates.io builds where ../cloud_sync_ui/frontend
    // is outside the packaged crate directory.
    let resolved_frontend_override: Option<String> = if !in_workspace {
        env::var("DEP_CLOUD_SYNC_UI_FRONTEND_FRONTEND_DIR")
            .ok()
            .filter(|p| PathBuf::from(p).is_dir())
            .map(|p| p.replace('\\', "/"))
    } else {
        None
    };

    // 1. Determine target triple
    let target = env::var("TARGET").unwrap_or_else(|_| "x86_64-pc-windows-msvc".to_string());

    if target.contains("android") || target.contains("ios") {
        if let Some(ref frontend_dir) = resolved_frontend_override {
            let cfg = format!(r#"{{"build":{{"frontendDist":"{}"}}}}"#, frontend_dir);
            if env::var("TAURI_CONFIG").is_err() {
                env::set_var("TAURI_CONFIG", &cfg);
            }
            println!("cargo:rustc-env=TAURI_CONFIG={}", cfg);
        }
        tauri_build::build();
        return;
    }

    // 2. Determine profile (debug vs release)
    let profile = env::var("PROFILE").unwrap_or_else(|_| "debug".to_string());

    let workspace_dir = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .expect("failed to resolve workspace directory");

    // 3. Locate target binary name
    let mut bin_name = "cloud_sync_daemon".to_string();
    if target.contains("windows") {
        bin_name.push_str(".exe");
    }

    let sidecar_target_dir = workspace_dir.join("target").join("sidecar");

    // Only build cloud_sync_daemon sidecar if explicitly requested via BUILD_SIDECAR=1
    // to avoid recursive Cargo invocations during workspace check/test.
    if in_workspace && env::var("BUILD_SIDECAR").map(|v| v == "1").unwrap_or(false) {
        let mut cargo_cmd = Command::new("cargo");
        cargo_cmd.args([
            "build",
            "--bin",
            "cloud_sync_daemon",
            "--all-features",
            "--target-dir",
            sidecar_target_dir.to_str().unwrap(),
        ]);
        if profile == "release" {
            cargo_cmd.arg("--release");
        }
        cargo_cmd.env_remove("CARGO_ENCODED_RUSTFLAGS");
        cargo_cmd.env_remove("RUSTFLAGS");
        cargo_cmd.current_dir(workspace_dir);

        let status = cargo_cmd
            .status()
            .expect("failed to run cargo build for cloud_sync_daemon");
        if !status.success() {
            panic!("Failed to build cloud_sync_daemon");
        }
    }

    // 4-6. Stage sidecar binary only in local workspace builds so packaged crate
    // verification (cargo publish / cargo install) never mutates the source directory.
    if in_workspace {
        let candidate_paths: Vec<PathBuf> = if profile == "release" {
            vec![
                workspace_dir.join("target").join("release").join(&bin_name),
                workspace_dir
                    .join("target")
                    .join(&target)
                    .join("release")
                    .join(&bin_name),
                sidecar_target_dir.join("release").join(&bin_name),
                sidecar_target_dir
                    .join(&target)
                    .join("release")
                    .join(&bin_name),
            ]
        } else {
            vec![
                workspace_dir.join("target").join(&profile).join(&bin_name),
                workspace_dir
                    .join("target")
                    .join(&target)
                    .join(&profile)
                    .join(&bin_name),
                sidecar_target_dir.join(&profile).join(&bin_name),
                sidecar_target_dir
                    .join(&target)
                    .join(&profile)
                    .join(&bin_name),
                workspace_dir.join("target").join("debug").join(&bin_name),
            ]
        };

        let found_bin = candidate_paths
            .into_iter()
            .filter(|p| p.is_file())
            .max_by_key(|p| {
                p.metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(std::time::SystemTime::UNIX_EPOCH)
            });

        let dest_dir = manifest_dir.join("binaries");
        fs::create_dir_all(&dest_dir).unwrap();

        let dest_bin_name = format!(
            "cloud_sync_daemon-{}{}",
            target,
            if target.contains("windows") {
                ".exe"
            } else {
                ""
            }
        );
        let dest_bin_path = dest_dir.join(dest_bin_name);

        if let Some(src_bin_path) = found_bin {
            let _ = fs::copy(&src_bin_path, &dest_bin_path);
            // Also ensure temp directory copy is updated if on windows
            if target.contains("windows") {
                if let Ok(temp_dir) = env::var("TEMP") {
                    let temp_dest = PathBuf::from(temp_dir).join(&bin_name);
                    let _ = fs::copy(&src_bin_path, &temp_dest);
                }
            }
        } else if !dest_bin_path.exists() {
            // Create placeholder file so Tauri bundling / validation doesn't fail on missing resource
            let _ = fs::write(&dest_bin_path, b"");
        }
    }

    // 6.5 Generate required icons from app_icon.png if missing
    let icons_dir = manifest_dir.join("icons");
    let app_icon_path = icons_dir.join("app_icon.png");
    let icon_ico_path = icons_dir.join("icon.ico");
    let icon_128_path = icons_dir.join("128x128.png");

    if app_icon_path.exists() && (!icon_ico_path.exists() || !icon_128_path.exists()) {
        if let Ok(file_bytes) = std::fs::read(&app_icon_path) {
            if let Ok(img) = image::load_from_memory(&file_bytes) {
                if !icon_128_path.exists() {
                    let resized_128 =
                        img.resize_exact(128, 128, image::imageops::FilterType::Lanczos3);
                    let rgba_128 = resized_128.to_rgba8();
                    let _ = rgba_128.save(&icon_128_path);
                }

                if !icon_ico_path.exists() {
                    // Save icon.ico (containing standard sizes)
                    let mut icon_dir = ico::IconDir::new(ico::ResourceType::Icon);
                    for size in [16, 32, 48, 64, 128, 256] {
                        let resized =
                            img.resize_exact(size, size, image::imageops::FilterType::Lanczos3);
                        let rgba = resized.to_rgba8();
                        if let Ok(entry) =
                            ico::IconDirEntry::encode(&ico::IconImage::from_rgba_data(
                                size,
                                size,
                                rgba.into_raw(),
                            ))
                        {
                            icon_dir.add_entry(entry);
                        }
                    }
                    if let Ok(file) = std::fs::File::create(&icon_ico_path) {
                        let _ = icon_dir.write(file);
                    }
                }
            }
        }
    }

    // 7. Prevent tauri-build 2.6.3 copy_binaries bug on modern Cargo layouts,
    // and inject resolved frontendDist when building outside the workspace.
    if let Some(ref frontend_dir) = resolved_frontend_override {
        let cfg = format!(
            r#"{{"build":{{"frontendDist":"{}"}},"bundle":{{"externalBin":[]}}}}"#,
            frontend_dir
        );
        if env::var("TAURI_CONFIG").is_err() {
            env::set_var("TAURI_CONFIG", &cfg);
        }
        println!("cargo:rustc-env=TAURI_CONFIG={}", cfg);
    } else if env::var("TAURI_CONFIG").is_err() {
        env::set_var("TAURI_CONFIG", r#"{"bundle":{"externalBin":[]}}"#);
    }

    // 8. Invoke tauri_build
    tauri_build::build();
}
